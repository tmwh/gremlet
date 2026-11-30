//! Where the API bearer token is kept: the macOS keychain, or a file only the
//! user can read. The webview never stores it; it asks the Rust side for it.

use std::collections::BTreeMap;
use std::path::PathBuf;

use crate::HostError;

/// A store of one bearer token per instance origin.
#[derive(Clone, Debug)]
pub enum TokenStore {
    /// A JSON file readable only by its user.
    File(PathBuf),
    /// Generic passwords in the login keychain, under this service name.
    #[cfg(target_os = "macos")]
    Keychain {
        /// The keychain item's service name.
        service: String,
    },
}

fn failure(error: impl std::fmt::Display) -> HostError {
    HostError::Tokens(error.to_string())
}

impl TokenStore {
    /// The token saved for `origin`.
    pub fn get(&self, origin: &str) -> Result<Option<String>, HostError> {
        match self {
            Self::File(path) => Ok(read_file(path)?.remove(origin)),
            #[cfg(target_os = "macos")]
            Self::Keychain { service } => {
                match security_framework::passwords::get_generic_password(service, origin) {
                    Ok(bytes) => Ok(Some(String::from_utf8(bytes).map_err(failure)?)),
                    Err(error) if error.code() == ERR_SEC_ITEM_NOT_FOUND => Ok(None),
                    Err(error) => Err(failure(error)),
                }
            }
        }
    }

    /// Save the token for `origin`, replacing any earlier one.
    pub fn set(&self, origin: &str, token: &str) -> Result<(), HostError> {
        match self {
            Self::File(path) => {
                let mut tokens = read_file(path)?;
                tokens.insert(origin.to_owned(), token.to_owned());
                write_file(path, &tokens)
            }
            #[cfg(target_os = "macos")]
            Self::Keychain { service } => security_framework::passwords::set_generic_password(
                service,
                origin,
                token.as_bytes(),
            )
            .map_err(failure),
        }
    }

    /// Forget the token for `origin`. Nothing happens when there is none.
    pub fn clear(&self, origin: &str) -> Result<(), HostError> {
        match self {
            Self::File(path) => {
                let mut tokens = read_file(path)?;
                if tokens.remove(origin).is_some() {
                    write_file(path, &tokens)?;
                }
                Ok(())
            }
            #[cfg(target_os = "macos")]
            Self::Keychain { service } => {
                match security_framework::passwords::delete_generic_password(service, origin) {
                    Ok(()) => Ok(()),
                    Err(error) if error.code() == ERR_SEC_ITEM_NOT_FOUND => Ok(()),
                    Err(error) => Err(failure(error)),
                }
            }
        }
    }
}

#[cfg(target_os = "macos")]
const ERR_SEC_ITEM_NOT_FOUND: i32 = -25300;

fn read_file(path: &PathBuf) -> Result<BTreeMap<String, String>, HostError> {
    match std::fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text).map_err(failure),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
        Err(error) => Err(failure(error)),
    }
}

fn write_file(path: &PathBuf, tokens: &BTreeMap<String, String>) -> Result<(), HostError> {
    use std::io::Write as _;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(failure)?;
    }
    let temporary = path.with_extension("json.tmp");
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(&temporary).map_err(failure)?;
    file.write_all(&serde_json::to_vec(tokens).map_err(failure)?)
        .map_err(failure)?;
    std::fs::rename(&temporary, path).map_err(failure)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_store_keeps_a_token_per_origin_privately() {
        let home = tempfile::tempdir().expect("tempdir");
        let store = TokenStore::File(home.path().join("tokens.json"));
        assert_eq!(store.get("https://a.example").expect("get"), None);
        store.set("https://a.example", "one").expect("set");
        store.set("https://b.example", "two").expect("set");
        store.set("https://a.example", "three").expect("replace");
        assert_eq!(
            store.get("https://a.example").expect("get").as_deref(),
            Some("three")
        );
        assert_eq!(
            store.get("https://b.example").expect("get").as_deref(),
            Some("two")
        );
        store.clear("https://a.example").expect("clear");
        store.clear("https://a.example").expect("clear again");
        assert_eq!(store.get("https://a.example").expect("get"), None);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(home.path().join("tokens.json"))
                .expect("metadata")
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }

    /// Touches the real login keychain under a throwaway service name and
    /// deletes it again. Run on purpose: `cargo test -p gremlet-desktop-host -- --ignored`.
    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "uses the login keychain"]
    fn the_keychain_store_round_trips_a_token() {
        let service = format!("dev.gremlet.desktop.test-{}", std::process::id());
        let store = TokenStore::Keychain { service };
        let origin = "https://keychain-test.invalid";
        assert_eq!(store.get(origin).expect("get"), None);
        store.set(origin, "secret-one").expect("set");
        store.set(origin, "secret-two").expect("replace");
        let read = store.get(origin).expect("get");
        store.clear(origin).expect("clear");
        assert_eq!(read.as_deref(), Some("secret-two"));
        assert_eq!(store.get(origin).expect("get"), None);
    }
}
