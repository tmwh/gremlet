//! The server's configuration (architecture section 16.2, INS-3, INS-12): defaults,
//! then the container host's `PORT` and `DATABASE_URL`, then one TOML file, then
//! `GREMLET_*` environment variables, then command-line flags. An unknown key in
//! the file or an unknown `GREMLET_*` variable stops the server.

use std::collections::BTreeSet;
use std::fmt;
use std::net::{IpAddr, Ipv4Addr};
use std::path::{Path, PathBuf};

use anyhow::{Context, bail, ensure};
use figment::Figment;
use figment::providers::{Env, Format, Toml};
use gremlet_ops::{BlobStore, S3Config};
use serde::Deserialize;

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

/// The configuration. It holds the database password, so it is never logged.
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
        let config: Self = figment.extract().context("invalid configuration")?;
        config.validate()?;
        Ok(config)
    }

    fn validate(&self) -> anyhow::Result<()> {
        ensure!(
            self.database_url.starts_with("postgres://")
                || self.database_url.starts_with("postgresql://"),
            "database_url must be a postgres:// or postgresql:// URL"
        );
        ensure!(
            self.database_max_connections >= 1,
            "database_max_connections must be at least 1"
        );
        tracing_subscriber::EnvFilter::try_new(&self.log_level)
            .map_err(|error| anyhow::anyhow!("log_level is not a valid filter: {error}"))?;
        Ok(())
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
