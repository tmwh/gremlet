//! The worker's HTTPS requests to /worker/v1 (section 4.2).

use std::sync::Arc;

use prost::Message;
use reqwest::header::{AUTHORIZATION, CONTENT_TYPE};
use reqwest::redirect::Policy;
use reqwest::{Method, StatusCode};

use gremlet_core::blob::{BlobHash, MAX_WORKER_BLOB_BYTES};
use gremlet_proto::v1::{
    ChallengeRequest, ChallengeResponse, CheckpointReady, CheckpointReceipt, DriveChanges,
    DriveChangesResult, EnrollRequest, EnrollResponse, ManifestReceipt, MissingChunks,
    PairingStatus, ServerInfo, SessionDivergence, SessionManifest, StartPairingRequest,
    StartPairingResponse, TokenRequest, TokenResponse, WorkspaceChanges,
};
use gremlet_proto::{
    CONTENT_TYPE as PROTOBUF,
    paths::{self, BLOB_PREFIX, RUN_PREFIX, SESSION_PREFIX, WORKSPACE_PREFIX},
};

/// What the platform said to a session manifest or a workspace checkpoint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CopyAnswer<T> {
    /// Stored.
    Accepted(T),
    /// These chunks are not stored for this worker: upload them and send again.
    Missing(Vec<BlobHash>),
    /// This worker no longer holds the attempt or the workspace, or a newer copy is current.
    Stale,
}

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
    /// The answer was not the expected protobuf message or blob.
    #[error("the platform sent a malformed answer")]
    Malformed,
    /// The upload or expected download exceeds the worker blob limit.
    #[error("the blob exceeds the worker blob size limit")]
    BlobTooLarge,
    /// The upload does not match its content address.
    #[error("the blob to upload does not match its hash")]
    BlobHashMismatch,
}

/// A client of one platform's worker endpoints.
#[derive(Clone, Debug)]
pub struct Api {
    http: reqwest::Client,
    origin: String,
    tls: Arc<rustls::ClientConfig>,
}

/// TLS with the operating system's trust store and the ring provider.
pub(crate) fn tls_config() -> Result<rustls::ClientConfig, ApiError> {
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
            .redirect(Policy::custom(|attempt| {
                if attempt
                    .previous()
                    .last()
                    .is_some_and(|url| url.path().contains(BLOB_PREFIX))
                {
                    attempt.stop()
                } else {
                    Policy::default().redirect(attempt)
                }
            }))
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

    /// Check for a blob using the current worker access token.
    pub async fn head_blob(&self, access_token: &str, hash: BlobHash) -> Result<bool, ApiError> {
        let response = self
            .blob_request(Method::HEAD, access_token, hash)
            .send()
            .await
            .map_err(blob_transport)?;
        match response.status() {
            StatusCode::OK => Ok(true),
            StatusCode::NOT_FOUND => Ok(false),
            status => Err(blob_status(status)),
        }
    }

    /// Upload a blob using the current worker access token. A repeated upload
    /// of the same content is successful.
    pub async fn put_blob(
        &self,
        access_token: &str,
        hash: BlobHash,
        body: &[u8],
    ) -> Result<(), ApiError> {
        if body.len() > MAX_WORKER_BLOB_BYTES {
            return Err(ApiError::BlobTooLarge);
        }
        if BlobHash::digest(body) != hash {
            return Err(ApiError::BlobHashMismatch);
        }
        let response = self
            .blob_request(Method::PUT, access_token, hash)
            .header(CONTENT_TYPE, "application/octet-stream")
            .body(body.to_vec())
            .send()
            .await
            .map_err(blob_transport)?;
        match response.status() {
            StatusCode::NO_CONTENT => Ok(()),
            status => Err(blob_status(status)),
        }
    }

    /// Download a blob using the current worker access token. Returns
    /// `None` if absent, or the bytes after verifying the expected size and hash.
    pub async fn get_blob(
        &self,
        access_token: &str,
        hash: BlobHash,
        expected_size: usize,
    ) -> Result<Option<Vec<u8>>, ApiError> {
        if expected_size > MAX_WORKER_BLOB_BYTES {
            return Err(ApiError::BlobTooLarge);
        }
        let mut response = self
            .blob_request(Method::GET, access_token, hash)
            .send()
            .await
            .map_err(blob_transport)?;
        match response.status() {
            StatusCode::OK => {}
            StatusCode::NOT_FOUND => return Ok(None),
            status => return Err(blob_status(status)),
        }
        if response
            .content_length()
            .is_some_and(|len| len != expected_size as u64)
        {
            return Err(ApiError::Malformed);
        }
        let mut body = Vec::with_capacity(expected_size);
        while let Some(chunk) = response.chunk().await.map_err(blob_transport)? {
            if chunk.len() > expected_size - body.len() {
                return Err(ApiError::Malformed);
            }
            body.extend_from_slice(&chunk);
        }
        if body.len() != expected_size || BlobHash::digest(&body) != hash {
            return Err(ApiError::Malformed);
        }
        Ok(Some(body))
    }

    /// Send a session manifest (section 6.2).
    pub async fn put_manifest(
        &self,
        access_token: &str,
        manifest: &SessionManifest,
    ) -> Result<CopyAnswer<u64>, ApiError> {
        let url = format!(
            "{}{SESSION_PREFIX}{}/manifest",
            self.origin, manifest.session_id
        );
        let request = self.http.put(url).body(manifest.encode_to_vec());
        let answer = self.copy_request(access_token, request).await?;
        Ok(match answer {
            CopyAnswer::Accepted(body) => CopyAnswer::Accepted(
                ManifestReceipt::decode(body)
                    .map_err(|_| ApiError::Malformed)?
                    .version,
            ),
            CopyAnswer::Missing(hashes) => CopyAnswer::Missing(hashes),
            CopyAnswer::Stale => CopyAnswer::Stale,
        })
    }

    /// The session's current copy, for the attempt this worker holds. `None` when there is
    /// none or the worker does not hold the attempt.
    pub async fn get_manifest(
        &self,
        access_token: &str,
        session_id: &str,
        run_id: &str,
        attempt: u32,
    ) -> Result<Option<SessionManifest>, ApiError> {
        let safe = |text: &str| text.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
        if !safe(session_id) || !safe(run_id) {
            return Ok(None);
        }
        let url = format!(
            "{}{SESSION_PREFIX}{session_id}/manifest?run_id={run_id}&attempt={attempt}",
            self.origin
        );
        self.optional(access_token, self.http.get(url)).await
    }

    /// Tell the platform that files it never acknowledged were kept aside (section 6.3).
    pub async fn report_divergence(
        &self,
        access_token: &str,
        session_id: &str,
        report: &SessionDivergence,
    ) -> Result<(), ApiError> {
        let url = format!("{}{SESSION_PREFIX}{session_id}/divergence", self.origin);
        let response = self
            .http
            .post(url)
            .bearer_auth(access_token)
            .header(CONTENT_TYPE, PROTOBUF)
            .body(report.encode_to_vec())
            .send()
            .await
            .map_err(blob_transport)?;
        match response.status() {
            StatusCode::NO_CONTENT => Ok(()),
            status => Err(blob_status(status)),
        }
    }

    /// Send what a run changed in its workspace (section 6.5).
    pub async fn put_changes(
        &self,
        access_token: &str,
        changes: &WorkspaceChanges,
    ) -> Result<(), ApiError> {
        let url = format!(
            "{}{WORKSPACE_PREFIX}{}/changes",
            self.origin, changes.workspace_id
        );
        let response = self
            .http
            .post(url)
            .bearer_auth(access_token)
            .header(CONTENT_TYPE, PROTOBUF)
            .body(changes.encode_to_vec())
            .timeout(std::time::Duration::from_secs(120))
            .send()
            .await
            .map_err(blob_transport)?;
        match response.status() {
            StatusCode::NO_CONTENT => Ok(()),
            status => Err(blob_status(status)),
        }
    }

    /// Write back what a run changed in its workspace's Drives (section 8.8), after the content
    /// was uploaded; the answer says what the platform did with each file.
    /// Upload content a run's write-back uses, recorded for the run's attempt.
    pub async fn put_drive_content(
        &self,
        access_token: &str,
        run_id: &str,
        attempt: u32,
        hash: BlobHash,
        body: &[u8],
    ) -> Result<(), ApiError> {
        if !run_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
        {
            return Err(ApiError::Malformed);
        }
        if body.len() > MAX_WORKER_BLOB_BYTES {
            return Err(ApiError::BlobTooLarge);
        }
        if BlobHash::digest(body) != hash {
            return Err(ApiError::BlobHashMismatch);
        }
        let url = format!("{}{RUN_PREFIX}{run_id}/drive/{attempt}/{hash}", self.origin);
        let response = self
            .http
            .put(url)
            .bearer_auth(access_token)
            .header(CONTENT_TYPE, "application/octet-stream")
            .body(body.to_vec())
            .timeout(std::time::Duration::from_secs(120))
            .send()
            .await
            .map_err(blob_transport)?;
        let status = response.status();
        if status == StatusCode::NO_CONTENT {
            return Ok(());
        }
        let message = response.text().await.unwrap_or_default();
        if message.is_empty() {
            return Err(blob_status(status));
        }
        Err(ApiError::Status {
            status: status.as_u16(),
            message: message.chars().take(500).collect(),
        })
    }

    pub async fn put_drive_changes(
        &self,
        access_token: &str,
        changes: &DriveChanges,
    ) -> Result<DriveChangesResult, ApiError> {
        if !changes
            .run_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
        {
            return Err(ApiError::Malformed);
        }
        let url = format!("{}{RUN_PREFIX}{}/drive", self.origin, changes.run_id);
        let response = self
            .http
            .post(url)
            .bearer_auth(access_token)
            .header(CONTENT_TYPE, PROTOBUF)
            .body(changes.encode_to_vec())
            .timeout(std::time::Duration::from_secs(120))
            .send()
            .await
            .map_err(blob_transport)?;
        match response.status() {
            StatusCode::OK => {}
            status => return Err(blob_status(status)),
        }
        let body = response.bytes().await.map_err(blob_transport)?;
        DriveChangesResult::decode(body).map_err(|_| ApiError::Malformed)
    }

    /// Send a workspace checkpoint (section 6.5).
    pub async fn put_checkpoint(
        &self,
        access_token: &str,
        checkpoint: &CheckpointReady,
    ) -> Result<CopyAnswer<CheckpointReceipt>, ApiError> {
        let url = format!(
            "{}{WORKSPACE_PREFIX}{}/checkpoints",
            self.origin, checkpoint.workspace_id
        );
        let request = self.http.post(url).body(checkpoint.encode_to_vec());
        let answer = self.copy_request(access_token, request).await?;
        Ok(match answer {
            CopyAnswer::Accepted(body) => CopyAnswer::Accepted(
                CheckpointReceipt::decode(body).map_err(|_| ApiError::Malformed)?,
            ),
            CopyAnswer::Missing(hashes) => CopyAnswer::Missing(hashes),
            CopyAnswer::Stale => CopyAnswer::Stale,
        })
    }

    /// A checkpoint of a workspace this worker holds.
    pub async fn get_checkpoint(
        &self,
        access_token: &str,
        workspace_id: &str,
        checkpoint_id: &str,
    ) -> Result<Option<CheckpointReady>, ApiError> {
        let url = format!(
            "{}{WORKSPACE_PREFIX}{workspace_id}/checkpoints/{checkpoint_id}",
            self.origin
        );
        self.optional(access_token, self.http.get(url)).await
    }

    async fn copy_request(
        &self,
        access_token: &str,
        request: reqwest::RequestBuilder,
    ) -> Result<CopyAnswer<prost::bytes::Bytes>, ApiError> {
        let response = request
            .bearer_auth(access_token)
            .header(CONTENT_TYPE, PROTOBUF)
            .timeout(std::time::Duration::from_secs(120))
            .send()
            .await
            .map_err(blob_transport)?;
        let status = response.status();
        let body = response.bytes().await.map_err(blob_transport)?;
        match status {
            StatusCode::OK => Ok(CopyAnswer::Accepted(body)),
            StatusCode::CONFLICT => {
                let missing = MissingChunks::decode(body).map_err(|_| ApiError::Malformed)?;
                let hashes = missing
                    .chunks
                    .iter()
                    .map(|bytes| BlobHash::from_bytes(bytes).ok_or(ApiError::Malformed))
                    .collect::<Result<_, _>>()?;
                Ok(CopyAnswer::Missing(hashes))
            }
            StatusCode::PRECONDITION_FAILED => Ok(CopyAnswer::Stale),
            status => Err(blob_status(status)),
        }
    }

    async fn optional<T: Message + Default>(
        &self,
        access_token: &str,
        request: reqwest::RequestBuilder,
    ) -> Result<Option<T>, ApiError> {
        let response = request
            .bearer_auth(access_token)
            .timeout(std::time::Duration::from_secs(120))
            .send()
            .await
            .map_err(blob_transport)?;
        match response.status() {
            StatusCode::OK => {}
            StatusCode::NOT_FOUND => return Ok(None),
            status => return Err(blob_status(status)),
        }
        let body = response.bytes().await.map_err(blob_transport)?;
        T::decode(body).map(Some).map_err(|_| ApiError::Malformed)
    }

    fn blob_request(
        &self,
        method: Method,
        access_token: &str,
        hash: BlobHash,
    ) -> reqwest::RequestBuilder {
        self.http
            .request(method, format!("{}{BLOB_PREFIX}{hash}", self.origin))
            .bearer_auth(access_token)
            .timeout(std::time::Duration::from_secs(120))
    }
}

fn blob_transport(error: reqwest::Error) -> ApiError {
    ApiError::Transport(error.without_url().to_string())
}

fn blob_status(status: StatusCode) -> ApiError {
    ApiError::Status {
        status: status.as_u16(),
        message: status
            .canonical_reason()
            .unwrap_or("unexpected blob endpoint status")
            .to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
    use tokio::net::TcpListener;
    use tokio::task::JoinHandle;

    const TOKEN: &str = "unit-test-worker";
    const BODY: &[u8] = b"blob";

    async fn mock_blob_endpoint(
        method: Method,
        hash: BlobHash,
        upload: &'static [u8],
        reply: &'static str,
    ) -> (Api, JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let api =
            Api::new(&format!("http://{}", listener.local_addr().expect("addr"))).expect("client");
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.expect("connect");
            let mut request = BufReader::new(&mut stream);
            let mut line = String::new();
            request.read_line(&mut line).await.expect("request line");
            assert_eq!(line, format!("{method} {BLOB_PREFIX}{hash} HTTP/1.1\r\n"));
            let mut authenticated = false;
            let mut content_length = 0;
            loop {
                line.clear();
                assert_ne!(request.read_line(&mut line).await.expect("header"), 0);
                if line == "\r\n" {
                    break;
                }
                let (name, value) = line.split_once(':').expect("HTTP header");
                if name.eq_ignore_ascii_case("authorization") {
                    authenticated = value.trim() == format!("Bearer {TOKEN}");
                }
                if name.eq_ignore_ascii_case("content-length") {
                    content_length = value.trim().parse().expect("body length");
                }
            }
            assert!(authenticated);
            assert_eq!(content_length, upload.len());
            let mut body = vec![0; content_length];
            request.read_exact(&mut body).await.expect("request body");
            assert_eq!(body, upload);
            stream.write_all(reply.as_bytes()).await.expect("response");
        });
        (api, server)
    }

    #[tokio::test]
    async fn blob_requests_use_worker_auth_and_handle_absence() {
        let hash = BlobHash::digest(BODY);
        let (api, server) =
            mock_blob_endpoint(Method::HEAD, hash, b"", "HTTP/1.1 200 OK\r\n\r\n").await;
        assert!(api.head_blob(TOKEN, hash).await.expect("blob present"));
        server.await.expect("HEAD 200");

        let missing = "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n";
        let (api, server) = mock_blob_endpoint(Method::HEAD, hash, b"", missing).await;
        assert!(!api.head_blob(TOKEN, hash).await.expect("blob absent"));
        server.await.expect("HEAD 404");

        let (api, server) = mock_blob_endpoint(Method::GET, hash, b"", missing).await;
        assert_eq!(
            api.get_blob(TOKEN, hash, BODY.len()).await.expect("GET"),
            None
        );
        server.await.expect("GET 404");

        for _ in 0..2 {
            let (api, server) =
                mock_blob_endpoint(Method::PUT, hash, BODY, "HTTP/1.1 204 No Content\r\n\r\n")
                    .await;
            api.put_blob(TOKEN, hash, BODY).await.expect("upload");
            server.await.expect("PUT 204");
        }
    }

    #[tokio::test]
    async fn blob_download_checks_size_and_hash() {
        let hash = BlobHash::digest(BODY);
        for reply in [
            "HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nblob",
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nbl\r\n2\r\nob\r\n0\r\n\r\n",
        ] {
            let (api, server) = mock_blob_endpoint(Method::GET, hash, b"", reply).await;
            assert_eq!(
                api.get_blob(TOKEN, hash, BODY.len())
                    .await
                    .expect("GET")
                    .as_deref(),
                Some(BODY)
            );
            server.await.expect("GET 200");
        }

        for reply in [
            "HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nblobs",
            "HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nfail",
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nblo\r\n0\r\n\r\n",
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n4\r\nblob\r\n1\r\ns\r\n0\r\n\r\n",
        ] {
            let (api, server) = mock_blob_endpoint(Method::GET, hash, b"", reply).await;
            assert!(matches!(
                api.get_blob(TOKEN, hash, BODY.len()).await,
                Err(ApiError::Malformed)
            ));
            server.await.expect("bad GET");
        }
    }

    #[tokio::test]
    async fn blob_rejects_invalid_inputs_before_sending() {
        let api = Api::new("http://127.0.0.1:1").expect("client");
        let hash = BlobHash::digest(BODY);
        let oversized = vec![0; MAX_WORKER_BLOB_BYTES + 1];
        assert!(matches!(
            api.put_blob(TOKEN, hash, &oversized).await,
            Err(ApiError::BlobTooLarge)
        ));
        assert!(matches!(
            api.get_blob(TOKEN, hash, oversized.len()).await,
            Err(ApiError::BlobTooLarge)
        ));
        assert!(matches!(
            api.put_blob(TOKEN, hash, b"wrong hash").await,
            Err(ApiError::BlobHashMismatch)
        ));
    }

    #[tokio::test]
    async fn blob_upload_does_not_follow_redirects_or_expose_response_body() {
        let hash = BlobHash::digest(BODY);
        let (api, server) = mock_blob_endpoint(
            Method::PUT,
            hash,
            BODY,
            "HTTP/1.1 307 Temporary Redirect\r\nLocation: /redirect\r\nContent-Length: 4\r\n\r\nblob",
        )
        .await;
        match api.put_blob(TOKEN, hash, BODY).await {
            Err(ApiError::Status {
                status: 307,
                message,
            }) => {
                assert_eq!(message, "Temporary Redirect");
            }
            other => panic!("unexpected upload result: {other:?}"),
        }
        server.await.expect("PUT 307");
    }
}
