//! What a paired worker keeps on disk: its registration and its key (section
//! 4.2). The private key never leaves the machine: it lives in the macOS
//! keychain, or in a file only the worker's user can read.

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use ed25519_dalek::SigningKey;
use serde::{Deserialize, Serialize};

const STATE_FILE: &str = "worker.json";
const KEY_FILE: &str = "worker.key";
const LOCK_FILE: &str = "worker.lock";
/// The private key's file in the state directory, for the file key store.
pub(crate) const KEY_FILE_NAME: &str = KEY_FILE;
#[cfg(target_os = "macos")]
const KEYCHAIN_SERVICE: &str = "dev.gremlet.worker";

/// Where the private key is kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyStore {
    /// A file readable only by the worker's user, in the state directory.
    File,
    /// The login keychain (macOS only).
    Keychain,
}

impl KeyStore {
    /// The keychain on macOS, a file elsewhere.
    pub fn platform_default() -> Self {
        if cfg!(target_os = "macos") {
            Self::Keychain
        } else {
            Self::File
        }
    }
}

/// A paired worker's registration.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkerState {
    /// The platform's origin, for example `https://gremlet.example.com`.
    pub server_url: String,
    /// The worker's id.
    pub worker_id: String,
    /// The organization the worker belongs to.
    pub organization_id: String,
    /// The platform instance, bound into every authentication signature.
    pub instance_id: String,
    /// Where the private key is.
    pub key_store: KeyStore,
    /// The key's fingerprint, as shown at pairing.
    pub key_fingerprint: String,
}

/// A failure reading or writing the worker's state.
#[derive(Debug, thiserror::Error)]
pub enum StateError {
    /// A file could not be read or written.
    #[error("{path}: {source}")]
    Io {
        /// The file.
        path: PathBuf,
        /// The cause.
        source: std::io::Error,
    },
    /// The state file is not valid.
    #[error("{path} is not a valid worker state file: {source}")]
    Corrupt {
        /// The file.
        path: PathBuf,
        /// The cause.
        source: serde_json::Error,
    },
    /// The key is missing or malformed.
    #[error("the worker's private key is missing or malformed in the {0:?} key store")]
    Key(KeyStore),
    /// The keychain refused.
    #[error("keychain: {0}")]
    Keychain(String),
    /// This platform has no keychain.
    #[error("the keychain key store is only available on macOS")]
    NoKeychain,
}

/// The directory that holds a worker's state.
#[derive(Clone, Debug)]
pub struct StateDir {
    path: PathBuf,
}

impl StateDir {
    /// A state directory at `path`.
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    /// The default location: `~/Library/Application Support/gremlet/worker` on
    /// macOS, `$XDG_STATE_HOME/gremlet/worker` or `~/.local/state/gremlet/worker`
    /// elsewhere. None when there is no home directory.
    pub fn default_path() -> Option<PathBuf> {
        let home = std::env::var_os("HOME").map(PathBuf::from);
        if cfg!(target_os = "macos") {
            return home.map(|home| home.join("Library/Application Support/gremlet/worker"));
        }
        std::env::var_os("XDG_STATE_HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .or_else(|| home.map(|home| home.join(".local/state")))
            .map(|base| base.join("gremlet/worker"))
    }

    /// The directory.
    pub fn path(&self) -> &Path {
        &self.path
    }

    fn io(&self, file: &str) -> impl FnOnce(std::io::Error) -> StateError {
        let path = self.path.join(file);
        move |source| StateError::Io { path, source }
    }

    /// The registration, or None when this directory has not been paired.
    pub fn load(&self) -> Result<Option<WorkerState>, StateError> {
        let path = self.path.join(STATE_FILE);
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(source) => return Err(StateError::Io { path, source }),
        };
        serde_json::from_str(&text)
            .map(Some)
            .map_err(|source| StateError::Corrupt { path, source })
    }

    /// Write the registration atomically.
    pub fn save(&self, state: &WorkerState) -> Result<(), StateError> {
        self.create_dir()?;
        let text = serde_json::to_string_pretty(state).map_err(|source| StateError::Corrupt {
            path: self.path.join(STATE_FILE),
            source,
        })?;
        let temporary = format!("{STATE_FILE}.tmp");
        write_private(&self.path.join(&temporary), text.as_bytes()).map_err(self.io(&temporary))?;
        fs::rename(self.path.join(&temporary), self.path.join(STATE_FILE))
            .map_err(self.io(STATE_FILE))
    }

    /// Store the private key.
    pub fn save_key(&self, store: KeyStore, key: &SigningKey) -> Result<(), StateError> {
        match store {
            KeyStore::File => {
                self.create_dir()?;
                write_private(&self.path.join(KEY_FILE), key.as_bytes()).map_err(self.io(KEY_FILE))
            }
            KeyStore::Keychain => self.keychain_set(key),
        }
    }

    /// Read the private key.
    pub fn load_key(&self, store: KeyStore) -> Result<SigningKey, StateError> {
        let bytes = match store {
            KeyStore::File => fs::read(self.path.join(KEY_FILE)).map_err(self.io(KEY_FILE))?,
            KeyStore::Keychain => self.keychain_get()?,
        };
        let seed: [u8; 32] = bytes
            .as_slice()
            .try_into()
            .map_err(|_| StateError::Key(store))?;
        Ok(SigningKey::from_bytes(&seed))
    }

    /// Delete the key and the registration. True when there was a registration.
    pub fn forget(&self) -> Result<bool, StateError> {
        let Some(state) = self.load()? else {
            return Ok(false);
        };
        match state.key_store {
            KeyStore::File => {
                remove_if_present(&self.path.join(KEY_FILE)).map_err(self.io(KEY_FILE))?
            }
            KeyStore::Keychain => self.keychain_delete()?,
        }
        remove_if_present(&self.path.join(STATE_FILE)).map_err(self.io(STATE_FILE))?;
        Ok(true)
    }

    /// Take the exclusive lock of this directory without waiting. None when
    /// another process holds it. The lock lasts as long as the returned file
    /// is open.
    pub fn lock(&self) -> Result<Option<fs::File>, StateError> {
        self.create_dir()?;
        let file = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.path.join(LOCK_FILE))
            .map_err(self.io(LOCK_FILE))?;
        match file.try_lock() {
            Ok(()) => Ok(Some(file)),
            Err(fs::TryLockError::WouldBlock) => Ok(None),
            Err(fs::TryLockError::Error(source)) => Err(StateError::Io {
                path: self.path.join(LOCK_FILE),
                source,
            }),
        }
    }

    fn create_dir(&self) -> Result<(), StateError> {
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder.create(&self.path).map_err(|source| StateError::Io {
            path: self.path.clone(),
            source,
        })
    }

    #[cfg(target_os = "macos")]
    fn keychain_account(&self) -> String {
        fs::canonicalize(&self.path)
            .unwrap_or_else(|_| self.path.clone())
            .display()
            .to_string()
    }

    #[cfg(target_os = "macos")]
    fn keychain_set(&self, key: &SigningKey) -> Result<(), StateError> {
        self.create_dir()?;
        security_framework::passwords::set_generic_password(
            KEYCHAIN_SERVICE,
            &self.keychain_account(),
            key.as_bytes(),
        )
        .map_err(|error| StateError::Keychain(error.to_string()))
    }

    #[cfg(target_os = "macos")]
    fn keychain_get(&self) -> Result<Vec<u8>, StateError> {
        security_framework::passwords::get_generic_password(
            KEYCHAIN_SERVICE,
            &self.keychain_account(),
        )
        .map_err(|error| StateError::Keychain(error.to_string()))
    }

    #[cfg(target_os = "macos")]
    fn keychain_delete(&self) -> Result<(), StateError> {
        match security_framework::passwords::delete_generic_password(
            KEYCHAIN_SERVICE,
            &self.keychain_account(),
        ) {
            Ok(()) => Ok(()),
            Err(error) if error.code() == security_framework_sys_item_not_found() => Ok(()),
            Err(error) => Err(StateError::Keychain(error.to_string())),
        }
    }

    #[cfg(not(target_os = "macos"))]
    fn keychain_set(&self, _key: &SigningKey) -> Result<(), StateError> {
        Err(StateError::NoKeychain)
    }

    #[cfg(not(target_os = "macos"))]
    fn keychain_get(&self) -> Result<Vec<u8>, StateError> {
        Err(StateError::NoKeychain)
    }

    #[cfg(not(target_os = "macos"))]
    fn keychain_delete(&self) -> Result<(), StateError> {
        Err(StateError::NoKeychain)
    }
}

/// errSecItemNotFound.
#[cfg(target_os = "macos")]
const fn security_framework_sys_item_not_found() -> i32 {
    -25300
}

/// The fingerprint of a public key as the platform shows it:
/// `SHA256:` and the unpadded base64 of its SHA-256.
pub fn fingerprint(public_key: &[u8; 32]) -> String {
    use base64::Engine as _;
    use sha2::Digest as _;
    format!(
        "SHA256:{}",
        base64::engine::general_purpose::STANDARD_NO_PAD.encode(sha2::Sha256::digest(public_key))
    )
}

fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

fn remove_if_present(path: &Path) -> std::io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> WorkerState {
        WorkerState {
            server_url: "http://localhost:8080".to_owned(),
            worker_id: "w".to_owned(),
            organization_id: "o".to_owned(),
            instance_id: "i".to_owned(),
            key_store: KeyStore::File,
            key_fingerprint: "SHA256:x".to_owned(),
        }
    }

    #[test]
    fn a_file_key_round_trips_and_is_private() {
        let dir = tempfile::tempdir().unwrap();
        let state_dir = StateDir::new(dir.path().join("worker"));
        assert_eq!(state_dir.load().unwrap(), None);

        let key = SigningKey::from_bytes(&[7; 32]);
        state_dir.save_key(KeyStore::File, &key).unwrap();
        state_dir.save(&state()).unwrap();
        assert_eq!(state_dir.load().unwrap(), Some(state()));
        assert_eq!(
            state_dir.load_key(KeyStore::File).unwrap().as_bytes(),
            key.as_bytes()
        );

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = fs::metadata(dir.path().join("worker").join(KEY_FILE))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }

        assert!(state_dir.forget().unwrap());
        assert_eq!(state_dir.load().unwrap(), None);
        assert!(state_dir.load_key(KeyStore::File).is_err());
        assert!(!state_dir.forget().unwrap());
    }
}
