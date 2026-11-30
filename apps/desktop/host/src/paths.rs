//! Where the desktop app keeps its state, and the instance URL's shape.

use std::path::{Path, PathBuf};

use gremlet_worker::{KeyStore, StateDir};
use url::Url;

use crate::{HostError, TokenStore};

/// When set, every file the app writes lives under this directory and the
/// worker's key is a file there. For tests and for trying the app out without
/// touching the real worker state or the keychain.
pub const HOME_ENV: &str = "GREMLET_DESKTOP_HOME";

/// The app's files.
#[derive(Clone, Debug)]
pub struct Paths {
    state_dir: PathBuf,
    settings_file: PathBuf,
    key_store: KeyStore,
    token_store: TokenStore,
}

impl Paths {
    /// The real locations (shared with `gremlet worker`, section 12.5), or
    /// the isolated ones when [`HOME_ENV`] is set.
    pub fn from_env() -> Result<Self, HostError> {
        if let Some(home) = std::env::var_os(HOME_ENV).filter(|home| !home.is_empty()) {
            return Ok(Self::isolated(PathBuf::from(home)));
        }
        let state_dir = StateDir::default_path().ok_or(HostError::NoHome)?;
        let config_dir = state_dir.parent().ok_or(HostError::NoHome)?;
        let settings_file = config_dir.join("desktop.json");
        #[cfg(target_os = "macos")]
        let token_store = TokenStore::Keychain {
            service: "dev.gremlet.desktop".to_owned(),
        };
        #[cfg(not(target_os = "macos"))]
        let token_store = TokenStore::File(config_dir.join("tokens.json"));
        Ok(Self {
            state_dir,
            settings_file,
            key_store: KeyStore::platform_default(),
            token_store,
        })
    }

    /// Everything under `home`, with a file key store.
    pub fn isolated(home: impl AsRef<Path>) -> Self {
        let home = home.as_ref();
        Self {
            state_dir: home.join("worker"),
            settings_file: home.join("desktop.json"),
            key_store: KeyStore::File,
            token_store: TokenStore::File(home.join("tokens.json")),
        }
    }

    pub(crate) fn state_dir(&self) -> StateDir {
        StateDir::new(&self.state_dir)
    }

    pub(crate) fn settings_file(&self) -> &Path {
        &self.settings_file
    }

    pub(crate) fn key_store(&self) -> KeyStore {
        self.key_store
    }

    pub(crate) fn token_store(&self) -> &TokenStore {
        &self.token_store
    }
}

/// The origin of an instance: an HTTP(S) URL without credentials, path,
/// query, or fragment. Returned without a trailing slash.
pub fn normalize_instance_url(raw: &str) -> Result<String, HostError> {
    let invalid = || HostError::InvalidInstanceUrl(raw.trim().to_owned());
    let url = Url::parse(raw.trim()).map_err(|_| invalid())?;
    let bare = matches!(url.scheme(), "http" | "https")
        && url.host().is_some()
        && url.username().is_empty()
        && url.password().is_none()
        && url.path() == "/"
        && url.query().is_none()
        && url.fragment().is_none();
    if !bare {
        return Err(invalid());
    }
    Ok(url.origin().ascii_serialization())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_origins_only() {
        assert_eq!(
            normalize_instance_url(" https://gremlet.example.com/ ").expect("origin"),
            "https://gremlet.example.com"
        );
        assert_eq!(
            normalize_instance_url("http://127.0.0.1:8080").expect("origin"),
            "http://127.0.0.1:8080"
        );
        for bad in [
            "gremlet.example.com",
            "ftp://example.com",
            "https://user:pw@example.com",
            "https://example.com/app",
            "https://example.com/?a=1",
            "https://example.com/#x",
            "",
        ] {
            assert!(normalize_instance_url(bad).is_err(), "{bad} was accepted");
        }
    }

    #[test]
    fn isolated_paths_use_a_file_key_store() {
        let paths = Paths::isolated("/tmp/somewhere");
        assert_eq!(paths.key_store(), KeyStore::File);
        assert!(paths.state_dir().path().starts_with("/tmp/somewhere"));
    }
}
