//! Registration with an enrollment token, without a person (section 4.2).

use ed25519_dalek::SigningKey;

use gremlet_proto::v1::EnrollRequest;

use crate::api::{Api, ApiError};
use crate::inventory;
use crate::state::{KeyStore, StateDir, StateError, WorkerState, fingerprint};

/// Why enrollment failed.
#[derive(Debug, thiserror::Error)]
pub enum EnrollError {
    /// This state directory already belongs to a registered worker.
    #[error("this machine is already registered as worker {0}; run `gremlet worker forget` first")]
    AlreadyPaired(String),
    /// The platform refused the token.
    #[error("the platform refused the enrollment token: {0}")]
    Refused(String),
    /// A request failed.
    #[error(transparent)]
    Api(ApiError),
    /// The state could not be saved.
    #[error(transparent)]
    State(#[from] StateError),
}

/// Register this machine with the platform at `server_url` using an
/// enrollment token an admin created: generate a key, enroll, and save the key
/// and the registration in `dir`. The worker joins the token's organization
/// and pool with no one confirming it.
pub async fn enroll(
    server_url: &str,
    dir: &StateDir,
    key_store: KeyStore,
    token: &str,
) -> Result<WorkerState, EnrollError> {
    if let Some(state) = dir.load()? {
        return Err(EnrollError::AlreadyPaired(state.worker_id));
    }
    let mut seed = [0; 32];
    getrandom::fill(&mut seed)
        .map_err(|error| EnrollError::Api(ApiError::Transport(error.to_string())))?;
    let key = SigningKey::from_bytes(&seed);
    let public_key = key.verifying_key().to_bytes();

    let api = Api::new(server_url).map_err(EnrollError::Api)?;
    let enrolled = api
        .enroll(&EnrollRequest {
            enrollment_token: token.trim().to_owned(),
            public_key: public_key.to_vec(),
            hostname: inventory::hostname(),
            os: inventory::os().to_owned(),
            arch: inventory::arch().to_owned(),
            worker_version: crate::VERSION.to_owned(),
        })
        .await
        .map_err(|error| match error {
            ApiError::Status {
                status: 401 | 409,
                message,
            } => EnrollError::Refused(message),
            other => EnrollError::Api(other),
        })?;
    let state = WorkerState {
        server_url: server_url.trim_end_matches('/').to_owned(),
        worker_id: enrolled.worker_id,
        organization_id: enrolled.organization_id,
        instance_id: enrolled.instance_id,
        key_store,
        key_fingerprint: fingerprint(&public_key),
    };
    dir.save_key(key_store, &key)?;
    dir.save(&state)?;
    Ok(state)
}
