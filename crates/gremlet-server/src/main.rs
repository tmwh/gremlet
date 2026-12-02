//! The platform binary: configuration and role wiring.

mod config;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context;
use axum::Router;
use clap::Parser;
use gremlet_ops::{BlobStore, Keyring, MasterKeyCheck, Platform};
use tokio::net::TcpListener;
use tracing_subscriber::EnvFilter;

use crate::config::{Config, LogFormat, Role};

use gremlet_integrations as _;

const CONNECT_ATTEMPTS: u32 = 30;

/// The Gremlet platform server.
#[derive(Parser)]
#[command(version = gremlet_core::build_info::version_with_commit())]
struct Args {
    /// A TOML configuration file.
    #[arg(long, env = "GREMLET_CONFIG")]
    config: Option<PathBuf>,
    /// The roles to run, comma-separated: api, gateway, orchestrator, or all.
    #[arg(long)]
    roles: Option<String>,
}

#[tokio::main]
async fn main() -> ExitCode {
    let args = Args::parse();
    let mut config = match Config::load(args.config.as_deref(), args.roles.as_deref()) {
        Ok(config) => config,
        Err(error) => {
            eprintln!("gremlet-server: {error:#}");
            return ExitCode::from(2);
        }
    };
    let keys = match config.open_master_key() {
        Ok(master_key) => Keyring::new(master_key),
        Err(error) => {
            eprintln!("gremlet-server: {error:#}");
            return ExitCode::from(2);
        }
    };
    let objects = match config.open_blob_store() {
        Ok(objects) => objects,
        Err(error) => {
            eprintln!("gremlet-server: {error:#}");
            return ExitCode::from(2);
        }
    };
    let filter = EnvFilter::new(&config.log_level);
    match config.log_format {
        LogFormat::Json => tracing_subscriber::fmt()
            .json()
            .with_env_filter(filter)
            .init(),
        LogFormat::Text => tracing_subscriber::fmt().with_env_filter(filter).init(),
    }
    match run(config, keys, objects).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!(error = format!("{error:#}"), "gremlet-server stopped");
            ExitCode::FAILURE
        }
    }
}

async fn run(config: Config, keys: Keyring, objects: BlobStore) -> anyhow::Result<()> {
    let platform = Arc::new(
        connect(&config, keys)
            .await?
            .with_blob_store(objects)
            .with_terminal_settings(config.terminal_settings())
            .with_drive_quota(config.drive_quota_mib)
            .with_github(config.github_settings()?)?
            .with_push(config.push_settings()?),
    );
    platform.serve_toolset();
    if config.database_migrate {
        platform.migrate().await?;
        tracing::info!("database migrations applied");
    }
    if platform.verify_master_key().await? == MasterKeyCheck::Recorded {
        tracing::info!("this database is now bound to the configured master key");
    }

    let mut app: Router = gremlet_api::health_router(platform.clone());
    for role in &config.roles.0 {
        match role {
            Role::Api => {
                if let Some(code) = platform.prepare_setup().await? {
                    tracing::warn!(
                        setup_code = %code,
                        "no user exists yet: create the first administrator with this one-time setup code (POST /v1/setup)"
                    );
                }
                app = app.merge(gremlet_api::router(platform.clone()));
            }
            Role::Gateway => {
                let instance_id = platform.instance_id().await?;
                let uploads = (config.database_max_connections as usize / 2).max(1);
                let mut config = gremlet_gateway::GatewayConfig::new(instance_id.to_string(), None);
                config.max_uploads = uploads;
                let sessions = platform
                    .sessions()
                    .context("blob storage is not configured")?;
                let gateway = gremlet_gateway::Gateway::with_sessions(
                    config,
                    platform.worker_store(),
                    sessions.clone(),
                )
                .with_runs(platform.clone());
                app = app.merge(gateway.router());
                // Workers get going_away and are marked offline before the process exits.
                tokio::spawn(async move {
                    shutdown().await;
                    gateway.shutdown();
                });
            }
            Role::Orchestrator => {
                // Runs reach workers through the run outbox, which every gateway replica sends.
                let orchestrator = gremlet_orchestrator::Orchestrator::new(
                    platform.clone(),
                    Arc::new(gremlet_ops::scheduler::Scheduler),
                    Arc::new(platform.runs().clone()),
                );
                tokio::spawn(orchestrator.run(shutdown()));
                // The daily retention job of section 11.7 for sessions and checkpoints.
                if let Some(sessions) = platform.sessions().cloned() {
                    tokio::spawn(async move {
                        let mut daily = tokio::time::interval(Duration::from_secs(24 * 60 * 60));
                        loop {
                            tokio::select! {
                                () = shutdown() => return,
                                _ = daily.tick() => {}
                            }
                            let policy = gremlet_ops::Retention::default();
                            if let Err(error) = sessions.apply_retention_everywhere(&policy).await {
                                tracing::warn!(%error, "session retention failed");
                            }
                        }
                    });
                }
            }
        }
    }

    let listener = TcpListener::bind((config.host, config.port))
        .await
        .with_context(|| format!("cannot listen on {}:{}", config.host, config.port))?;
    tracing::info!(address = %listener.local_addr()?, roles = %config.roles, "listening");
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown())
    .await
    .context("the HTTP server failed")
}

/// Connects to Postgres, waiting up to half a minute for it to come up.
async fn connect(config: &Config, keys: Keyring) -> anyhow::Result<Platform> {
    let mut attempt = 1;
    loop {
        match Platform::connect(
            &config.database_url,
            config.database_max_connections,
            keys.clone(),
        )
        .await
        {
            Ok(platform) => return Ok(platform),
            Err(error) if attempt < CONNECT_ATTEMPTS => {
                tracing::warn!(%error, attempt, "waiting for Postgres");
                attempt += 1;
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
            Err(error) => return Err(error.into()),
        }
    }
}

async fn shutdown() {
    let interrupt = tokio::signal::ctrl_c();
    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut signal) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            signal.recv().await;
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        _ = interrupt => {}
        _ = terminate => {}
    }
    tracing::info!("shutting down");
}
