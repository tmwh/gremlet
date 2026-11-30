//! The gremlet binary: worker daemon, client, MCP shim, and git credential helper.
//!
//! Only `gremlet worker` exists so far: pair this machine with a platform,
//! then run it as a worker.

use std::io::Write as _;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{Duration, SystemTime};

use clap::{Args, Parser, Subcommand, ValueEnum};
use tokio_util::sync::CancellationToken;

use gremlet_harness_claude_code as _;
use gremlet_harness_codex as _;
use gremlet_harness_omp as _;
use gremlet_worker::{KeyStore, RunError, RunOptions, StateDir, Worker, pair};

#[derive(Parser)]
#[command(
    name = "gremlet",
    version,
    about = "Gremlet: a company of AI agents, self-hosted."
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Run this machine as a worker of a Gremlet platform.
    Worker(WorkerArgs),
}

#[derive(Args)]
struct WorkerArgs {
    /// Where the worker keeps its registration [default: the platform's state directory].
    #[arg(long, env = "GREMLET_WORKER_STATE_DIR", global = true)]
    state_dir: Option<PathBuf>,

    #[command(subcommand)]
    command: WorkerCommand,
}

#[derive(Subcommand)]
enum WorkerCommand {
    /// Pair this machine with a platform by a code that a member confirms.
    Pair {
        /// The platform's address, for example https://gremlet.example.com.
        #[arg(long, env = "GREMLET_SERVER")]
        server: String,
        /// Where to keep the private key [default: keychain on macOS, file elsewhere].
        #[arg(long, value_enum)]
        key_store: Option<KeyStoreArg>,
    },
    /// Connect to the platform and stay connected.
    Run {
        /// The first reconnect delay's ceiling, in milliseconds.
        #[arg(long, default_value_t = 1_000, hide = true)]
        reconnect_min_ms: u64,
        /// The largest reconnect delay, in milliseconds.
        #[arg(long, default_value_t = 60_000, hide = true)]
        reconnect_max_ms: u64,
    },
    /// Show this machine's registration.
    Status,
    /// Delete this machine's key and registration.
    Forget,
}

#[derive(Clone, Copy, ValueEnum)]
enum KeyStoreArg {
    File,
    Keychain,
}

impl From<KeyStoreArg> for KeyStore {
    fn from(arg: KeyStoreArg) -> Self {
        match arg {
            KeyStoreArg::File => Self::File,
            KeyStoreArg::Keychain => Self::Keychain,
        }
    }
}

/// The exit code of a worker that was revoked: a supervisor must not restart it.
const EXIT_REVOKED: u8 = 3;

fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .with_writer(std::io::stderr)
        .init();
    let cli = Cli::parse();
    let runtime = match tokio::runtime::Runtime::new() {
        Ok(runtime) => runtime,
        Err(error) => return fail(&format!("cannot start the async runtime: {error}")),
    };
    match cli.command {
        Command::Worker(args) => runtime.block_on(worker(args)),
    }
}

fn fail(message: &str) -> ExitCode {
    eprintln!("error: {message}");
    ExitCode::FAILURE
}

async fn worker(args: WorkerArgs) -> ExitCode {
    let Some(path) = args.state_dir.or_else(StateDir::default_path) else {
        return fail("no home directory; pass --state-dir");
    };
    let dir = StateDir::new(path);
    match args.command {
        WorkerCommand::Pair { server, key_store } => {
            let key_store = key_store.map_or_else(KeyStore::platform_default, KeyStore::from);
            let paired = pair(&server, &dir, key_store, |code| {
                let minutes = code
                    .expires_at
                    .duration_since(SystemTime::now())
                    .unwrap_or_default()
                    .as_secs()
                    .div_ceil(60);
                println!("Pairing code: {}", code.code);
                println!(
                    "Confirm it at {} within {minutes} minutes.",
                    code.confirm_url
                );
                println!(
                    "Check that the key fingerprint shown there is {}.",
                    code.key_fingerprint
                );
                println!("Waiting for confirmation...");
                let _ = std::io::stdout().flush();
            })
            .await;
            match paired {
                Ok(state) => {
                    println!("Paired as worker {}.", state.worker_id);
                    println!("Start it with: gremlet worker run");
                    ExitCode::SUCCESS
                }
                Err(error) => fail(&error.to_string()),
            }
        }
        WorkerCommand::Run {
            reconnect_min_ms,
            reconnect_max_ms,
        } => {
            let options = RunOptions {
                reconnect_min: Duration::from_millis(reconnect_min_ms),
                reconnect_max: Duration::from_millis(reconnect_max_ms),
            };
            let worker = match Worker::load(dir, options) {
                Ok(worker) => worker,
                Err(error) => return fail(&error.to_string()),
            };
            let shutdown = CancellationToken::new();
            tokio::spawn(stop_on_signal(shutdown.clone()));
            match worker.run(shutdown).await {
                Ok(()) => ExitCode::SUCCESS,
                Err(RunError::Revoked) => {
                    eprintln!("error: {}", RunError::Revoked);
                    ExitCode::from(EXIT_REVOKED)
                }
                Err(error) => fail(&error.to_string()),
            }
        }
        WorkerCommand::Status => match dir.load() {
            Ok(Some(state)) => {
                println!("Worker:       {}", state.worker_id);
                println!("Organization: {}", state.organization_id);
                println!("Platform:     {}", state.server_url);
                println!(
                    "Key:          {} ({:?})",
                    state.key_fingerprint, state.key_store
                );
                println!("State:        {}", dir.path().display());
                ExitCode::SUCCESS
            }
            Ok(None) => fail("this machine is not paired; run `gremlet worker pair`"),
            Err(error) => fail(&error.to_string()),
        },
        WorkerCommand::Forget => match dir.forget() {
            Ok(true) => {
                println!("Deleted this machine's worker key and registration.");
                ExitCode::SUCCESS
            }
            Ok(false) => {
                println!("This machine is not paired.");
                ExitCode::SUCCESS
            }
            Err(error) => fail(&error.to_string()),
        },
    }
}

async fn stop_on_signal(shutdown: CancellationToken) {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let Ok(mut terminate) = signal(SignalKind::terminate()) else {
            let _ = tokio::signal::ctrl_c().await;
            shutdown.cancel();
            return;
        };
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = terminate.recv() => {}
        }
    }
    #[cfg(not(unix))]
    let _ = tokio::signal::ctrl_c().await;
    tracing::info!("stopping");
    shutdown.cancel();
}
