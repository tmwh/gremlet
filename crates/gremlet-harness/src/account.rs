use std::fmt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// A value that must never reach a log or an event, such as an API key.
#[derive(Clone)]
pub struct Secret(String);

impl Secret {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// The value, for handing to the harness process and nothing else.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(<redacted>)")
    }
}

/// What the harness signs in with (section 10.4).
#[derive(Debug, Clone)]
pub enum Credential {
    /// The login at the harness's standard location, made with the harness's own sign-in.
    Subscription { provider: String },
    /// Delivered for one attempt and handed to the harness process; never written to disk.
    ApiKey { provider: String, key: Secret },
}

/// What a run, an account status, or a sign-in hands the harness: its config root and what it
/// signs in with (sections 3.1 and 10.4). The root is the one `HarnessAdapter::login_home`
/// gives: the harness's standard location for the worker's user, or a root of Gremlet's own that
/// refers to the login there (D70). Never copied to another machine.
#[derive(Debug, Clone)]
pub struct AccountHome {
    pub label: String,
    pub dir: PathBuf,
    pub credential: Credential,
}

/// A harness's standard config root for the worker's user (D70): `$<env>` when the worker was
/// started with it, else `$HOME/<default>`. None without either.
pub fn standard_root(env: &str, default: &str) -> Option<PathBuf> {
    std::env::var_os(env)
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .filter(|home| !home.is_empty())
                .map(|home| PathBuf::from(home).join(default))
        })
}

/// Makes `dir` a config root of Gremlet's own whose login files, `files`, are links to the same
/// files in `standard`. Nothing is written in `standard`. A login file in `dir` that is not such
/// a link is an error, never replaced.
pub fn link_login(dir: &Path, standard: &Path, files: &[&str]) -> std::io::Result<()> {
    private_dir(dir)?;
    for name in files {
        let link = dir.join(name);
        let target = standard.join(name);
        match std::fs::symlink_metadata(&link) {
            Ok(meta) if meta.file_type().is_symlink() => {
                if std::fs::read_link(&link)? == target {
                    continue;
                }
                std::fs::remove_file(&link)?;
            }
            Ok(_) => {
                return Err(std::io::Error::other(format!(
                    "{} is not a link to the standard login",
                    link.display()
                )));
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(&target, &link)?;
        #[cfg(not(unix))]
        return Err(std::io::Error::other("login links need a Unix worker"));
    }
    Ok(())
}

/// Creates `dir` if needed, readable by the worker's user alone: a config root of Gremlet's own.
pub fn private_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// How the member signs in, in the sign-in terminal (section 3.9).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "method")]
pub enum LoginMethod {
    /// A URL opened in a browser, then a code pasted back into the terminal.
    Browser { provider: String },
    /// A URL and a user code entered in a browser on any device.
    DeviceCode { provider: String },
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AccountStatus {
    pub signed_in: bool,
    /// Who, in a form safe to show (an email or an account label). Never a token.
    pub identity_hint: Option<String>,
    pub plan: Option<String>,
    pub limits: Vec<LimitWindow>,
    pub notes: Vec<String>,
    /// The providers the login is signed in to, for a harness whose one login holds a login
    /// per provider (oh-my-pi, D28 with D67); empty for a harness with one provider.
    #[serde(default)]
    pub providers: Vec<String>,
    /// The harness reported its logins in a form the adapter does not recognise: whether it is
    /// signed in is unknown, and the notes say why.
    #[serde(default)]
    pub unreadable: bool,
}

/// One limit window of an account (sections 3.9 and 13.3).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LimitWindow {
    pub name: String,
    pub used_fraction: Option<f64>,
    pub resets_at: Option<String>,
    pub status: Option<String>,
}
