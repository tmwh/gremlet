//! Pairing by a code a member confirms (section 4.2).

use std::time::{Duration, SystemTime};

use ed25519_dalek::SigningKey;

use gremlet_proto::v1::{PairingState, StartPairingRequest};

use crate::api::{Api, ApiError};
use crate::inventory;
use crate::state::{KeyStore, StateDir, StateError, WorkerState};

/// A code to show the person who confirms it.
#[derive(Clone, Debug)]
pub struct PairingCode {
    /// "XXXX-XXXX".
    pub code: String,
    /// The platform's id for this pairing, which a signed-in client uses to
    /// confirm it without the code.
    pub pairing_id: String,
    /// This machine's host name, as the platform will show it.
    pub hostname: String,
    /// Where to confirm it.
    pub confirm_url: String,
    /// When it stops being accepted.
    pub expires_at: SystemTime,
    /// The fingerprint of this machine's new key, shown to the member.
    pub key_fingerprint: String,
}

/// Why pairing failed.
#[derive(Debug, thiserror::Error)]
pub enum PairError {
    /// This state directory already belongs to a paired worker.
    #[error("this machine is already paired as worker {0}; run `gremlet worker forget` first")]
    AlreadyPaired(String),
    /// Nobody confirmed the code in time.
    #[error("the pairing code expired before anyone confirmed it")]
    Expired,
    /// A request failed.
    #[error(transparent)]
    Api(#[from] ApiError),
    /// The state could not be saved.
    #[error(transparent)]
    State(#[from] StateError),
}

/// Register this machine with the platform at `server_url`: generate a key,
/// ask for a code, hand it to `show`, and wait until a member confirms it.
/// The key and the registration are saved in `dir` only once confirmed.
pub async fn pair(
    server_url: &str,
    dir: &StateDir,
    key_store: KeyStore,
    show: impl FnOnce(&PairingCode),
) -> Result<WorkerState, PairError> {
    if let Some(state) = dir.load()? {
        return Err(PairError::AlreadyPaired(state.worker_id));
    }
    let mut seed = [0; 32];
    getrandom::fill(&mut seed).map_err(|error| ApiError::Transport(error.to_string()))?;
    let key = SigningKey::from_bytes(&seed);

    let api = Api::new(server_url)?;
    let hostname = inventory::hostname();
    let started = api
        .start_pairing(&StartPairingRequest {
            public_key: key.verifying_key().to_bytes().to_vec(),
            hostname: hostname.clone(),
            os: inventory::os().to_owned(),
            arch: inventory::arch().to_owned(),
            worker_version: crate::VERSION.to_owned(),
        })
        .await?;
    let expires_at = started
        .expires_at
        .and_then(|at| SystemTime::try_from(at).ok())
        .unwrap_or_else(|| SystemTime::now() + Duration::from_secs(600));
    show(&PairingCode {
        code: started.code.clone(),
        pairing_id: started.pairing_id.clone(),
        hostname: hostname.clone(),
        confirm_url: started.confirm_url.clone(),
        expires_at,
        key_fingerprint: started.key_fingerprint.clone(),
    });

    loop {
        let status = match api
            .poll_pairing(&started.pairing_id, &started.poll_secret)
            .await
        {
            Ok(status) => status,
            Err(ApiError::Status { status: 404, .. }) => {
                return Err(PairError::Expired);
            }
            Err(error) => {
                if SystemTime::now() >= expires_at {
                    return Err(PairError::Expired);
                }
                tracing::warn!(%error, "pairing poll failed; retrying");
                tokio::time::sleep(Duration::from_secs(2)).await;
                continue;
            }
        };
        match status.state() {
            PairingState::Confirmed => {
                let state = WorkerState {
                    server_url: server_url.trim_end_matches('/').to_owned(),
                    worker_id: status.worker_id,
                    organization_id: status.organization_id,
                    instance_id: status.instance_id,
                    key_store,
                    key_fingerprint: started.key_fingerprint,
                };
                dir.save_key(key_store, &key)?;
                dir.save(&state)?;
                return Ok(state);
            }
            PairingState::Expired => return Err(PairError::Expired),
            PairingState::Pending | PairingState::Unspecified => {}
        }
    }
}
