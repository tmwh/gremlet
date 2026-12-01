//! The server's configuration (architecture section 16.2, INS-3, INS-12): defaults,
//! then the container host's `PORT` and `DATABASE_URL`, then one TOML file, then
//! `GREMLET_*` environment variables, then command-line flags. An unknown key in
//! the file or an unknown `GREMLET_*` variable stops the server.

use std::collections::BTreeSet;
use std::fmt;
use std::net::{IpAddr, Ipv4Addr};
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, bail, ensure};
use figment::error::Kind;
use figment::providers::{Env, Format, Toml};
use figment::{Error as FigmentError, Figment};
use gremlet_integrations::github::GitHubUrls;
use gremlet_ops::PushSettings;
use gremlet_ops::github::GitHubSettings;
use gremlet_ops::terminals::TerminalSettings;
use gremlet_ops::{BlobStore, MasterKey, S3Config};
use serde::Deserialize;
use url::Url;

/// A platform role (section 2.2). One process runs any non-empty set of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Api,
    Gateway,
    Orchestrator,
}

impl fmt::Display for Role {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Api => "api",
            Self::Gateway => "gateway",
            Self::Orchestrator => "orchestrator",
        })
    }
}

/// Roles as a list, or as one comma-separated string (`api,gateway`) for
/// environment variables and the command line.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(try_from = "RolesText")]
pub struct Roles(pub BTreeSet<Role>);

#[derive(Deserialize)]
#[serde(untagged)]
enum RolesText {
    List(Vec<Role>),
    Text(String),
}

impl TryFrom<RolesText> for Roles {
    type Error = String;

    fn try_from(value: RolesText) -> Result<Self, Self::Error> {
        let roles = match value {
            RolesText::List(roles) => roles.into_iter().collect(),
            RolesText::Text(text) => text
                .split(',')
                .map(str::trim)
                .filter(|role| !role.is_empty())
                .map(|role| match role {
                    "api" => Ok(Role::Api),
                    "gateway" => Ok(Role::Gateway),
                    "orchestrator" => Ok(Role::Orchestrator),
                    "all" => Err(String::new()),
                    other => Err(format!(
                        "unknown role {other:?}; the roles are api, gateway, orchestrator"
                    )),
                })
                .collect::<Result<BTreeSet<_>, _>>()
                .or_else(|error| {
                    if error.is_empty() {
                        Ok(all_roles().0)
                    } else {
                        Err(error)
                    }
                })?,
        };
        if roles.is_empty() {
            return Err("roles must name at least one role".into());
        }
        Ok(Self(roles))
    }
}

impl fmt::Display for Roles {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names: Vec<String> = self.0.iter().map(Role::to_string).collect();
        f.write_str(&names.join(","))
    }
}

fn all_roles() -> Roles {
    Roles([Role::Api, Role::Gateway, Role::Orchestrator].into())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogFormat {
    Json,
    Text,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum BlobBackend {
    #[default]
    Local,
    S3,
}

/// The configuration. It holds the database password and the master key, so it is never
/// logged.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    /// The address to listen on. HTTP, SSE, and the worker WebSocket share it.
    #[serde(default = "default_host")]
    pub host: IpAddr,
    #[serde(default = "default_port")]
    pub port: u16,
    #[serde(default = "all_roles")]
    pub roles: Roles,
    /// `postgres://user:password@host:port/database`.
    pub database_url: String,
    #[serde(default = "default_max_connections")]
    pub database_max_connections: u32,
    /// Apply pending migrations at startup (INS-4). Off when a separate job migrates.
    #[serde(default = "default_true")]
    pub database_migrate: bool,
    #[serde(default = "default_log_format")]
    pub log_format: LogFormat,
    /// A tracing filter, such as `info` or `gremlet=debug,info`.
    #[serde(default = "default_log_level")]
    pub log_level: String,
    /// The master key every secret and stored object is encrypted under: 32 random bytes
    /// in base64 (architecture section 10.5). Or `master_key_file`, a file holding it.
    master_key: Option<String>,
    master_key_file: Option<PathBuf>,
    #[serde(default)]
    blob_backend: BlobBackend,
    blob_directory: Option<PathBuf>,
    s3_bucket: Option<String>,
    s3_region: Option<String>,
    s3_endpoint: Option<String>,
    s3_access_key_id: Option<String>,
    s3_secret_access_key: Option<String>,
    s3_session_token: Option<String>,
    #[serde(default)]
    s3_allow_http: bool,
    /// A workspace terminal nothing goes through for this many minutes is closed (section 7.8).
    #[serde(default = "default_terminal_idle_minutes")]
    pub terminal_idle_minutes: u64,
    /// How long a workspace terminal whose connection dropped waits for a reattach.
    #[serde(default = "default_terminal_grace_seconds")]
    pub terminal_grace_seconds: u64,
    /// Open workspace terminals per member.
    #[serde(default = "default_terminal_limit_per_member")]
    pub terminal_limit_per_member: u32,
    /// Open workspace terminals per worker.
    #[serde(default = "default_terminal_limit_per_worker")]
    pub terminal_limit_per_worker: u32,
    /// The most each organization's Drives may hold, in MiB, counting every version they keep
    /// (DRV-1). Unset, there is no limit.
    pub drive_quota_mib: Option<u64>,
    /// The address people reach the instance at, such as `https://gremlet.example.com`: where
    /// GitHub sends the browser back while the App is set up (section 14.2).
    public_url: Option<String>,
    /// The GitHub the instance's App lives on: `https://github.com` unless it is GitHub
    /// Enterprise Server. `github_api_url` is its API.
    github_url: Option<String>,
    github_api_url: Option<String>,
}

fn default_host() -> IpAddr {
    IpAddr::V4(Ipv4Addr::UNSPECIFIED)
}

fn default_port() -> u16 {
    8080
}

fn default_max_connections() -> u32 {
    10
}

fn default_true() -> bool {
    true
}

fn default_terminal_idle_minutes() -> u64 {
    30
}

fn default_terminal_grace_seconds() -> u64 {
    60
}

fn default_terminal_limit_per_member() -> u32 {
    3
}

fn default_terminal_limit_per_worker() -> u32 {
    10
}

fn default_log_format() -> LogFormat {
    LogFormat::Json
}

fn default_log_level() -> String {
    "info".into()
}

impl Config {
    pub fn load(file: Option<&Path>, roles: Option<&str>) -> anyhow::Result<Self> {
        let mut figment = Figment::new().merge(Env::raw().only(&["PORT", "DATABASE_URL"]));
        if let Some(file) = file {
            if !file.is_file() {
                bail!("the configuration file {} does not exist", file.display());
            }
            figment = figment.merge(Toml::file_exact(file));
        }
        figment = figment.merge(Env::prefixed("GREMLET_").ignore(&["CONFIG"]));
        if let Some(roles) = roles {
            figment = figment.merge(("roles", roles));
        }
        let config: Self = figment
            .extract()
            .map_err(|error| anyhow::anyhow!(describe_errors(error)))?;
        config.validate()?;
        Ok(config)
    }

    fn validate(&self) -> anyhow::Result<()> {
        ensure!(
            self.database_url.starts_with("postgres://")
                || self.database_url.starts_with("postgresql://"),
            "{}: expected {}",
            setting_name("database_url"),
            setting_form("database_url")
        );
        ensure!(
            self.database_max_connections >= 1,
            "{}: expected {}",
            setting_name("database_max_connections"),
            setting_form("database_max_connections")
        );
        tracing_subscriber::EnvFilter::try_new(&self.log_level).map_err(|error| {
            anyhow::anyhow!(
                "{}: expected {} ({error})",
                setting_name("log_level"),
                setting_form("log_level")
            )
        })?;
        for key in ["terminal_idle_minutes", "terminal_grace_seconds"] {
            let value = if key == "terminal_idle_minutes" {
                self.terminal_idle_minutes
            } else {
                self.terminal_grace_seconds
            };
            ensure!(
                value >= 1,
                "{}: expected {}",
                setting_name(key),
                setting_form(key)
            );
        }
        ensure!(
            self.drive_quota_mib != Some(0),
            "{}: expected {}",
            setting_name("drive_quota_mib"),
            setting_form("drive_quota_mib")
        );
        self.github_settings()?;
        Ok(())
    }

    /// Where GitHub is and where the instance is reachable.
    pub fn github_settings(&self) -> anyhow::Result<GitHubSettings> {
        let parse = |name: &str, value: &str| -> anyhow::Result<Url> {
            let mut url = Url::parse(value)
                .ok()
                .filter(|url| matches!(url.scheme(), "https" | "http") && url.has_host())
                .with_context(|| format!("{name} must be an http:// or https:// URL"))?;
            if !url.path().ends_with('/') {
                let path = format!("{}/", url.path());
                url.set_path(&path);
            }
            Ok(url)
        };
        // Compose passes an unset variable as an empty one, which means "not set".
        fn set(value: &Option<String>) -> Option<&str> {
            value.as_deref().filter(|value| !value.trim().is_empty())
        }
        let mut urls = GitHubUrls::default();
        match (set(&self.github_url), set(&self.github_api_url)) {
            (None, None) => {}
            (Some(web), Some(api)) => {
                urls.web = parse("github_url", web)?;
                urls.api = parse("github_api_url", api)?;
            }
            _ => bail!("github_url and github_api_url are set together or not at all"),
        }
        Ok(GitHubSettings {
            urls,
            public_url: set(&self.public_url)
                .map(|url| parse("public_url", url))
                .transpose()?,
        })
    }

    /// How the instance pushes (section 12.3): an https public address is the contact push
    /// services see in the VAPID token.
    pub fn push_settings(&self) -> anyhow::Result<PushSettings> {
        let mut settings = PushSettings::default();
        if let Some(url) = self
            .github_settings()?
            .public_url
            .filter(|url| url.scheme() == "https")
        {
            settings.subject = url.origin().ascii_serialization();
        }
        Ok(settings)
    }

    /// The limits on workspace terminals.
    pub fn terminal_settings(&self) -> TerminalSettings {
        TerminalSettings {
            idle: Duration::from_secs(self.terminal_idle_minutes * 60),
            grace: Duration::from_secs(self.terminal_grace_seconds),
            per_member: self.terminal_limit_per_member,
            per_worker: self.terminal_limit_per_worker,
        }
    }

    /// Takes the master key out of the configuration and parses it. A missing, unreadable,
    /// or malformed key stops the server; no message repeats any part of it.
    pub fn open_master_key(&mut self) -> anyhow::Result<MasterKey> {
        let text = match (self.master_key.take(), self.master_key_file.take()) {
            (Some(_), Some(_)) => {
                bail!("set GREMLET_MASTER_KEY or GREMLET_MASTER_KEY_FILE, not both")
            }
            (Some(text), None) => zeroize::Zeroizing::new(text),
            (None, Some(file)) => {
                zeroize::Zeroizing::new(std::fs::read_to_string(&file).with_context(|| {
                    format!("cannot read the master key file {}", file.display())
                })?)
            }
            (None, None) => bail!(
                "no master key: every secret and stored object is encrypted under it. Make one \
                 once with `openssl rand -base64 32`, keep it with your backups, and give it to \
                 the server as GREMLET_MASTER_KEY or in the file GREMLET_MASTER_KEY_FILE names \
                 (deploy/README.md, \"Master key\")"
            ),
        };
        MasterKey::parse(&text)
            .map_err(|error| anyhow::anyhow!("the master key is malformed: {error}"))
    }

    pub fn open_blob_store(&mut self) -> anyhow::Result<BlobStore> {
        match self.blob_backend {
            BlobBackend::Local => {
                let directory = self
                    .blob_directory
                    .as_deref()
                    .unwrap_or_else(|| Path::new("objects"));
                BlobStore::local(directory).context("cannot open local blob storage")
            }
            BlobBackend::S3 => {
                let bucket = self
                    .s3_bucket
                    .take()
                    .context("GREMLET_S3_BUCKET is required for the s3 blob backend")?;
                let region = self.s3_region.take().unwrap_or_else(|| "us-east-1".into());
                BlobStore::s3(S3Config {
                    bucket,
                    region,
                    endpoint: self.s3_endpoint.take(),
                    access_key_id: self.s3_access_key_id.take(),
                    secret_access_key: self.s3_secret_access_key.take(),
                    session_token: self.s3_session_token.take(),
                    allow_http: self.s3_allow_http,
                })
                .context("cannot configure S3 blob storage")
            }
        }
    }
}

/// How a setting is named in the environment and in the file.
fn setting_name(key: &str) -> String {
    let variable = format!("GREMLET_{}", key.to_uppercase());
    match key {
        "database_url" => format!("DATABASE_URL (or {variable}, or `{key}` in the file)"),
        "port" => format!("{variable} (or PORT, or `{key}` in the file)"),
        _ => format!("{variable} (or `{key}` in the file)"),
    }
}

/// The form a setting's value takes.
fn setting_form(key: &str) -> &'static str {
    match key {
        "host" => "an IP address such as 0.0.0.0 or 127.0.0.1",
        "port" => "a port number from 1 to 65535",
        "roles" => "a comma-separated list of api, gateway, orchestrator, or all",
        "database_url" => "a URL of the form postgres://user:password@host:5432/database",
        "database_max_connections" => "a whole number of at least 1",
        "terminal_idle_minutes" | "terminal_grace_seconds" => "a whole number of at least 1",
        "terminal_limit_per_member" | "terminal_limit_per_worker" => "a whole number",
        "drive_quota_mib" => "a whole number of MiB of at least 1",
        "database_migrate" | "s3_allow_http" => "true or false",
        "log_format" => "json or text",
        "log_level" => "a tracing filter such as info or gremlet=debug,info",
        "blob_backend" => "local or s3",
        "blob_directory" | "master_key_file" => "a file system path",
        _ => "a valid value",
    }
}

/// One line for each setting that failed to load: the variable and the form it expects, never
/// the value, which can be a password or a key. The environment and the file read the same.
fn describe_errors(errors: FigmentError) -> String {
    errors
        .into_iter()
        .map(|error| match &error.kind {
            Kind::UnknownField(name, settings) => format!(
                "`{name}` is not a setting (GREMLET_{} or `{name}` in the file); the settings are {}",
                name.to_uppercase(),
                settings.join(", ")
            ),
            Kind::MissingField(key) => {
                format!("{} is not set: expected {}", setting_name(key), setting_form(key))
            }
            _ => match error.path.last() {
                Some(key) => format!("{}: expected {}", setting_name(key), setting_form(key)),
                None => format!("invalid configuration: {error}"),
            },
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
#[allow(clippy::result_large_err)]
mod tests {
    use figment::Jail;

    use super::*;

    fn load_in(jail: &Jail, file: Option<&str>, roles: Option<&str>) -> anyhow::Result<Config> {
        let path = file.map(|name| jail.directory().join(name));
        Config::load(path.as_deref(), roles)
    }

    #[test]
    fn a_container_host_needs_only_port_and_database_url() {
        Jail::expect_with(|jail| {
            jail.clear_env();
            jail.set_env("PORT", "5000");
            jail.set_env("DATABASE_URL", "postgresql://u:p@db:5432/railway");
            let config = load_in(jail, None, None).expect("loads");
            assert_eq!(config.port, 5000);
            assert_eq!(config.host, IpAddr::V4(Ipv4Addr::UNSPECIFIED));
            assert_eq!(config.database_url, "postgresql://u:p@db:5432/railway");
            assert_eq!(config.roles, all_roles());
            assert!(config.database_migrate);
            Ok(())
        });
    }

    #[test]
    fn the_file_then_gremlet_variables_then_flags_take_precedence() {
        Jail::expect_with(|jail| {
            jail.clear_env();
            jail.set_env("PORT", "5000");
            jail.set_env("DATABASE_URL", "postgres://from-host/db");
            jail.create_file(
                "gremlet.toml",
                "port = 7000\ndatabase_url = \"postgres://from-file/db\"\nroles = [\"api\", \"gateway\"]\nlog_format = \"text\"\n",
            )?;
            jail.set_env("GREMLET_PORT", "9000");
            let config = load_in(jail, Some("gremlet.toml"), Some("orchestrator")).expect("loads");
            assert_eq!(config.port, 9000);
            assert_eq!(config.database_url, "postgres://from-file/db");
            assert_eq!(config.roles, Roles([Role::Orchestrator].into()));
            assert_eq!(config.log_format, LogFormat::Text);
            Ok(())
        });
    }

    #[test]
    fn github_is_github_com_unless_both_of_its_addresses_are_set() {
        Jail::expect_with(|jail| {
            jail.clear_env();
            jail.set_env("DATABASE_URL", "postgres://db/gremlet");
            let settings = load_in(jail, None, None)
                .expect("loads")
                .github_settings()
                .expect("valid");
            assert_eq!(settings.urls.web.as_str(), "https://github.com/");
            assert_eq!(settings.urls.api.as_str(), "https://api.github.com/");
            assert_eq!(settings.public_url, None);

            jail.set_env("GREMLET_PUBLIC_URL", "https://gremlet.example.com");
            jail.set_env("GREMLET_GITHUB_URL", "https://git.example.com");
            jail.set_env("GREMLET_GITHUB_API_URL", "https://git.example.com/api/v3");
            let settings = load_in(jail, None, None)
                .expect("loads")
                .github_settings()
                .expect("valid");
            assert_eq!(settings.urls.web.as_str(), "https://git.example.com/");
            assert_eq!(
                settings.urls.api.as_str(),
                "https://git.example.com/api/v3/"
            );
            assert_eq!(
                settings.public_url.map(String::from).as_deref(),
                Some("https://gremlet.example.com/")
            );

            jail.set_env("GREMLET_GITHUB_API_URL", "ftp://git.example.com");
            let error = load_in(jail, None, None).err().expect("refused");
            assert!(format!("{error:#}").contains("github_api_url"), "{error:#}");

            for name in [
                "GREMLET_PUBLIC_URL",
                "GREMLET_GITHUB_URL",
                "GREMLET_GITHUB_API_URL",
            ] {
                jail.set_env(name, "");
            }
            let settings = load_in(jail, None, None)
                .expect("loads")
                .github_settings()
                .expect("empty values read as not set");
            assert_eq!(settings.urls.web.as_str(), "https://github.com/");
            assert_eq!(settings.urls.api.as_str(), "https://api.github.com/");
            assert_eq!(settings.public_url, None);
            Ok(())
        });
    }

    #[test]
    fn workspace_terminal_settings_default_and_are_set_in_the_file_or_by_variables() {
        Jail::expect_with(|jail| {
            jail.clear_env();
            jail.set_env("DATABASE_URL", "postgres://db/gremlet");
            let config = load_in(jail, None, None).expect("loads");
            assert_eq!(config.terminal_settings(), TerminalSettings::default());
            assert_eq!(
                config.terminal_settings().idle,
                Duration::from_secs(30 * 60)
            );

            jail.create_file("gremlet.toml", "terminal_limit_per_member = 1\n")?;
            jail.set_env("GREMLET_TERMINAL_IDLE_MINUTES", "5");
            jail.set_env("GREMLET_TERMINAL_GRACE_SECONDS", "15");
            jail.set_env("GREMLET_TERMINAL_LIMIT_PER_WORKER", "4");
            let config = load_in(jail, Some("gremlet.toml"), None).expect("loads");
            assert_eq!(
                config.terminal_settings(),
                TerminalSettings {
                    idle: Duration::from_secs(300),
                    grace: Duration::from_secs(15),
                    per_member: 1,
                    per_worker: 4,
                }
            );

            jail.set_env("GREMLET_TERMINAL_GRACE_SECONDS", "0");
            assert!(load_in(jail, None, None).is_err(), "a grace of nothing");
            Ok(())
        });
    }

    #[test]
    fn the_drive_quota_is_unset_by_default_and_is_set_in_mib() {
        Jail::expect_with(|jail| {
            jail.clear_env();
            jail.set_env("DATABASE_URL", "postgres://db/gremlet");
            let config = load_in(jail, None, None).expect("loads");
            assert_eq!(config.drive_quota_mib, None);

            jail.set_env("GREMLET_DRIVE_QUOTA_MIB", "2048");
            let config = load_in(jail, None, None).expect("loads");
            assert_eq!(config.drive_quota_mib, Some(2048));

            jail.set_env("GREMLET_DRIVE_QUOTA_MIB", "0");
            let refused = load_in(jail, None, None).err().expect("a quota of nothing");
            assert!(
                refused.to_string().contains("GREMLET_DRIVE_QUOTA_MIB"),
                "{refused}"
            );
            Ok(())
        });
    }

    #[test]
    fn unknown_keys_and_bad_values_are_refused() {
        Jail::expect_with(|jail| {
            jail.clear_env();
            jail.set_env("DATABASE_URL", "postgres://db/gremlet");
            jail.create_file("typo.toml", "prot = 9000\n")?;
            let error = load_in(jail, Some("typo.toml"), None)
                .err()
                .expect("refused");
            assert!(format!("{error:#}").contains("prot"), "{error:#}");

            let missing = load_in(jail, Some("missing.toml"), None)
                .err()
                .expect("refused");
            assert!(missing.to_string().contains("does not exist"));

            jail.set_env("GREMLET_LISTEN_ADDRESS", "x");
            let error = load_in(jail, None, None).err().expect("refused");
            assert!(format!("{error:#}").contains("listen_address"), "{error:#}");
            Ok(())
        });
        Jail::expect_with(|jail| {
            jail.clear_env();
            jail.set_env("DATABASE_URL", "mysql://db/gremlet");
            assert!(load_in(jail, None, None).is_err(), "not a Postgres URL");
            jail.set_env("DATABASE_URL", "postgres://db/gremlet");
            assert!(
                load_in(jail, None, Some("api,scheduler")).is_err(),
                "unknown role"
            );
            assert!(load_in(jail, None, Some("")).is_err(), "no role");
            jail.set_env("GREMLET_LOG_FORMAT", "xml");
            assert!(load_in(jail, None, None).is_err(), "unknown log format");
            Ok(())
        });
        Jail::expect_with(|jail| {
            jail.clear_env();
            assert!(
                load_in(jail, None, None).is_err(),
                "database_url is required"
            );
            Ok(())
        });
    }

    const KEY: &str = "WlpaWlpaWlpaWlpaWlpaWlpaWlpaWlpaWlpaWlpaWlo=";

    #[test]
    fn the_master_key_is_required_and_never_repeated_when_malformed() {
        Jail::expect_with(|jail| {
            jail.clear_env();
            jail.set_env("DATABASE_URL", "postgres://db/gremlet");
            let mut config = load_in(jail, None, None).expect("loads");
            let missing = config.open_master_key().expect_err("required");
            assert!(
                format!("{missing:#}").contains("GREMLET_MASTER_KEY"),
                "{missing:#}"
            );

            jail.set_env("GREMLET_MASTER_KEY", KEY);
            let mut config = load_in(jail, None, None).expect("loads");
            config.open_master_key().expect("a valid key");
            assert!(
                config.master_key.is_none(),
                "the key leaves the configuration"
            );

            for bad in ["c2hvcnQtbWFya2Vy", "not base64 marker!", "WlpaWlpa-marker"] {
                jail.set_env("GREMLET_MASTER_KEY", bad);
                let mut config = load_in(jail, None, None).expect("loads");
                let error = config.open_master_key().expect_err("malformed");
                let shown = format!("{error:#} {error:?}");
                assert!(shown.contains("malformed"), "{shown}");
                assert!(!shown.contains("marker") && !shown.contains(bad), "{shown}");
            }

            jail.create_file("master.key", &format!("{KEY}\n"))?;
            jail.set_env(
                "GREMLET_MASTER_KEY_FILE",
                jail.directory().join("master.key").display(),
            );
            let mut config = load_in(jail, None, None).expect("loads");
            assert!(config.open_master_key().is_err(), "both are refused");
            Ok(())
        });
        Jail::expect_with(|jail| {
            jail.clear_env();
            jail.set_env("DATABASE_URL", "postgres://db/gremlet");
            jail.create_file("master.key", &format!("{KEY}\n"))?;
            jail.set_env(
                "GREMLET_MASTER_KEY_FILE",
                jail.directory().join("master.key").display(),
            );
            let mut config = load_in(jail, None, None).expect("loads");
            config
                .open_master_key()
                .expect("a key file with a trailing newline");

            jail.set_env(
                "GREMLET_MASTER_KEY_FILE",
                jail.directory().join("absent.key").display(),
            );
            let mut config = load_in(jail, None, None).expect("loads");
            let error = config.open_master_key().expect_err("unreadable");
            assert!(format!("{error:#}").contains("absent.key"), "{error:#}");
            Ok(())
        });
    }

    #[test]
    fn default_storage_is_local_and_s3_requires_a_bucket() {
        Jail::expect_with(|jail| {
            jail.clear_env();
            jail.set_env("DATABASE_URL", "postgres://db/gremlet");
            let mut config = load_in(jail, None, None).expect("loads");
            assert_eq!(config.blob_backend, BlobBackend::Local);
            assert!(config.blob_directory.is_none());
            config.blob_directory = Some(jail.directory().join("custom-objects"));
            assert!(config.open_blob_store().is_ok());
            assert!(jail.directory().join("custom-objects").is_dir());

            jail.set_env("GREMLET_BLOB_BACKEND", "s3");
            let mut config = load_in(jail, None, None).expect("loads");
            let error = config
                .open_blob_store()
                .err()
                .expect("rejects missing bucket");
            assert!(error.to_string().contains("GREMLET_S3_BUCKET"));
            Ok(())
        });
    }
}
