//! The gremlet binary: worker daemon, client, MCP shim, and git credential helper.
//!
//! `gremlet worker` registers this machine with a platform, runs it as a
//! worker, controls the running worker, and checks it. `gremlet mcp-shim` is
//! the stdio MCP server a harness starts to reach the Gremlet toolset through
//! the worker.

use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use clap::{Args, CommandFactory, FromArgMatches, Parser, Subcommand, ValueEnum};
use tokio_util::sync::CancellationToken;

use gremlet_cli::client;
use gremlet_harness::HarnessAdapter;
use gremlet_harness::stub::StubAdapter;
use gremlet_harness_claude_code::ClaudeCode;
use gremlet_harness_codex::Codex;
use gremlet_harness_omp::Omp;
use gremlet_worker::{
    Accounts, Api, ApiRemote, CodexSandbox, ContainerConfig, ContainerLimits, ControlClient,
    ControlError, KeyStore, Outcome, PrivateAllowance, RunError, RunOptions, SessionRemote,
    Snapshot, StateDir, Status, Supervisor, SupervisorConfig, WebFetchSettings, Worker, doctor,
    doctor_runtime, enroll, git_credential_helper, mcp_shim, pair, probe_docker, register_checkout,
    registered_checkouts, unregister_checkout,
};

#[derive(Parser)]
#[command(
    name = "gremlet",
    version = gremlet_core::build_info::version_with_commit(),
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
    /// Serve the Gremlet toolset to a harness over standard input and output, through the
    /// worker's socket for one workspace. Harnesses start it; people do not.
    McpShim {
        /// The workspace's toolset socket.
        socket: PathBuf,
        /// Which server behind the socket: the toolset is `gremlet`.
        #[arg(long, default_value = "gremlet")]
        server: String,
    },
    /// git's credential helper for a repository the platform brokers, through the worker's
    /// socket for one workspace. The worker configures it for git; people do not run it.
    GitCredential {
        /// The workspace's toolset socket.
        socket: PathBuf,
        /// Ask for a credential that may only fetch.
        #[arg(long)]
        read_only: bool,
        /// What git asks: `get`, `store`, or `erase`.
        operation: String,
    },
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
    /// Register this machine with an enrollment token, without anyone confirming it.
    Enroll {
        /// The platform's address, for example https://gremlet.example.com.
        #[arg(long, env = "GREMLET_SERVER")]
        server: String,
        /// A file holding the enrollment token. Without it, the token is read from
        /// GREMLET_ENROLLMENT_TOKEN.
        #[arg(long)]
        token_file: Option<PathBuf>,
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
        /// The most attempts this worker runs at once.
        #[arg(long, env = "GREMLET_WORKER_MAX_ATTEMPTS", default_value_t = gremlet_worker::DEFAULT_MAX_ATTEMPTS)]
        max_attempts: u32,
        /// The scripted stub harness, for tests: it stands in for every harness a team can run.
        #[arg(
            long,
            env = "GREMLET_WORKER_STUB_HARNESS",
            hide = true,
            requires = "stub_script"
        )]
        stub_harness: Option<PathBuf>,
        /// The script the stub harness plays instead of a model.
        #[arg(long, env = "GREMLET_WORKER_STUB_SCRIPT", hide = true)]
        stub_script: Option<PathBuf>,
        /// Private networks, addresses, or host names web_fetch may reach on this machine's
        /// network, such as 10.20.0.0/16 or docs.internal; none by default.
        #[arg(
            long = "web-fetch-allow-private",
            env = "GREMLET_WORKER_WEB_FETCH_ALLOW_PRIVATE",
            value_delimiter = ','
        )]
        web_fetch_allow_private: Vec<PrivateAllowance>,
        #[command(flatten)]
        runtime: RuntimeArgs,
    },
    /// Show this machine's registration and the running worker's state.
    Status,
    /// Take no new runs until `gremlet worker resume`; current runs continue.
    Pause,
    /// Take new runs again after `gremlet worker pause`.
    Resume,
    /// Take no new runs, and stop the worker once the current ones end.
    Drain,
    /// Stop the running worker now.
    Stop,
    /// Check that this machine can run its worker, with a fix for each problem.
    Doctor {
        #[command(flatten)]
        runtime: RuntimeArgs,
    },
    /// Delete this machine's key and registration.
    Forget,
    /// Checkouts you already have that this worker may use as they are, for projects whose
    /// workspace mode on this worker is "existing".
    #[command(subcommand)]
    Checkout(CheckoutCommand),
}

#[derive(Subcommand)]
enum CheckoutCommand {
    /// Let the worker use the checkout at PATH. Gremlet never resets, cleans, or stashes over
    /// your own uncommitted work there: a run waits until the checkout is clean.
    Add {
        /// The top of the checkout.
        path: PathBuf,
        /// The repository's URL as the project names it [default: the checkout's origin].
        #[arg(long)]
        url: Option<String>,
    },
    /// The checkouts the worker may use.
    List,
    /// Stop using the checkout at PATH. Nothing in it is touched.
    Remove {
        /// The top of the checkout.
        path: PathBuf,
    },
}

/// Where the worker runs attempts (architecture section 7.2).
#[derive(Args, Clone)]
struct RuntimeArgs {
    /// `host` runs attempts in directories on this machine, for a personal worker; `container`
    /// runs every process in a Docker container, which a shared worker needs.
    #[arg(long, env = "GREMLET_WORKER_RUNTIME", value_enum, default_value_t = RuntimeKind::Host)]
    runtime: RuntimeKind,
    /// The workspace image containers start from.
    #[arg(long, env = "GREMLET_WORKER_IMAGE", default_value = gremlet_worker::IMAGE)]
    image: String,
    /// The bridge network workspace containers are attached to; made when missing.
    #[arg(long, env = "GREMLET_WORKER_NETWORK", default_value = gremlet_worker::NETWORK)]
    network: String,
    /// The CPUs one container may use.
    #[arg(long, env = "GREMLET_WORKER_CPUS", default_value_t = 2.0)]
    cpus: f64,
    /// The memory one container may use, in MiB.
    #[arg(long, env = "GREMLET_WORKER_MEMORY_MB", default_value_t = 4096)]
    memory_mb: u64,
    /// The processes and threads one container may run.
    #[arg(long, env = "GREMLET_WORKER_PIDS", default_value_t = 1024)]
    pids: u32,
    /// `namespaces` keeps Codex's own sandbox on in its containers; `container` turns it off
    /// and leaves the container as the only boundary.
    #[arg(
        long,
        env = "GREMLET_WORKER_CODEX_SANDBOX",
        default_value = "namespaces"
    )]
    codex_sandbox: CodexSandbox,
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
enum RuntimeKind {
    Host,
    Container,
}

impl RuntimeArgs {
    /// The container configuration, or `None` on the host.
    fn container(&self) -> Option<ContainerConfig> {
        (self.runtime == RuntimeKind::Container).then(|| ContainerConfig {
            image: self.image.clone(),
            network: self.network.clone(),
            limits: ContainerLimits {
                cpus: Some(self.cpus),
                memory_bytes: Some(self.memory_mb * 1024 * 1024),
                pids: Some(self.pids),
            },
            codex_sandbox: self.codex_sandbox,
            ..ContainerConfig::default()
        })
    }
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

/// The environment variable `gremlet worker enroll` reads the token from.
const ENROLLMENT_TOKEN_ENV: &str = "GREMLET_ENROLLMENT_TOKEN";

fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .with_writer(std::io::stderr)
        .init();
    let matches = client::commands(Cli::command()).get_matches();
    let runtime = match tokio::runtime::Runtime::new() {
        Ok(runtime) => runtime,
        Err(error) => return fail(&format!("cannot start the async runtime: {error}")),
    };
    if client::handles(&matches) {
        let code = runtime.block_on(async {
            let stop = CancellationToken::new();
            let signal = (matches.subcommand_matches("login").is_some()
                || matches
                    .subcommand_matches("issue")
                    .and_then(|issue| issue.subcommand_matches("follow"))
                    .is_some())
            .then(|| {
                let stop = stop.clone();
                tokio::spawn(async move {
                    if tokio::signal::ctrl_c().await.is_ok() {
                        stop.cancel();
                    }
                })
            });
            let result = client::run_system(
                &matches,
                &mut std::io::stdout(),
                &mut std::io::stderr(),
                &stop,
            )
            .await;
            if let Some(signal) = signal {
                signal.abort();
            }
            result
        });
        return ExitCode::from(code.expect("selected a member client command"));
    }
    let cli = Cli::from_arg_matches(&matches).unwrap_or_else(|error| error.exit());
    match cli.command {
        Command::Worker(args) => runtime.block_on(worker(args)),
        Command::McpShim { socket, server } => match runtime.block_on(mcp_shim(&socket, &server)) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => fail(&format!("the toolset socket {}: {error}", socket.display())),
        },
        Command::GitCredential {
            socket,
            read_only,
            operation,
        } => match git_credential_helper(&socket, &operation, read_only) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => fail(&format!("the toolset socket {}: {error}", socket.display())),
        },
    }
}

#[test]
fn member_commands_share_the_binary_without_shadowing_local_workers() {
    let root = client::commands(Cli::command());
    root.clone().debug_assert();
    let member = root
        .clone()
        .try_get_matches_from(["gremlet", "worker", "list"])
        .expect("platform worker list");
    assert!(client::handles(&member));
    let local = root
        .try_get_matches_from(["gremlet", "worker", "status"])
        .expect("local worker status");
    assert!(!client::handles(&local));
    assert!(matches!(
        Cli::from_arg_matches(&local)
            .expect("local dispatch")
            .command,
        Command::Worker(_)
    ));
}

/// The run supervisor of `gremlet worker run`: workspaces and spool under the state directory,
/// processes with a minimal environment taken from this one (section 7.6), and this binary as the
/// toolset shim.
fn supervisor(
    dir: &Path,
    stub: Option<(PathBuf, PathBuf)>,
    sessions: Option<Arc<dyn SessionRemote>>,
    container: Option<ContainerConfig>,
    web_fetch: WebFetchSettings,
) -> Result<Supervisor, String> {
    let shim = std::env::current_exe().map_err(|e| format!("cannot find this program: {e}"))?;
    let base_env: BTreeMap<String, String> = [
        "PATH", "HOME", "USER", "LOGNAME", "LANG", "LC_ALL", "TMPDIR",
    ]
    .into_iter()
    .filter_map(|name| {
        std::env::var(name)
            .ok()
            .map(|value| (name.to_owned(), value))
    })
    .collect();
    let mut config = match container {
        Some(container) => SupervisorConfig::container(dir, shim, container),
        None => SupervisorConfig::host(dir, shim, base_env),
    };
    match stub {
        Some((program, script)) => {
            let stub: Arc<dyn HarnessAdapter> = Arc::new(StubAdapter::new(program, script));
            for harness in ["stub", "claude-code", "codex", "omp"] {
                config = config.with_adapter(harness, stub.clone());
            }
        }
        None => {
            for (harness, adapter) in harnesses_on_path() {
                let name = match harness {
                    "claude_code" => "claude-code",
                    "oh_my_pi" => "omp",
                    other => other,
                };
                config = config.with_adapter(name, adapter);
            }
        }
    }
    if let Some(remote) = sessions {
        config = config.with_sessions(remote);
    }
    config = config.with_web_fetch(web_fetch);
    Supervisor::new(config).map_err(|e| e.to_string())
}

/// The worker's harness accounts (section 10.4): homes under the state directory, signed in
/// and checked with the harness found on PATH for each harness a team can run. With the stub
/// harness, the stub stands in for every one of them, so that a sign-in never reaches a
/// provider.
fn accounts(dir: &Path, stub: Option<(PathBuf, PathBuf)>) -> Accounts {
    let mut adapters: BTreeMap<String, Arc<dyn HarnessAdapter>> = BTreeMap::new();
    match stub {
        Some((program, script)) => {
            let stub: Arc<dyn HarnessAdapter> = Arc::new(StubAdapter::new(program, script));
            for harness in ["claude_code", "codex", "oh_my_pi"] {
                adapters.insert(harness.to_owned(), stub.clone());
            }
        }
        None => {
            adapters.extend(
                harnesses_on_path()
                    .into_iter()
                    .map(|(harness, adapter)| (harness.to_owned(), adapter)),
            );
        }
    }
    Accounts::new(dir, adapters)
}

/// The adapter of each harness whose program is on PATH, by the name a team gives the harness.
fn harnesses_on_path() -> Vec<(&'static str, Arc<dyn HarnessAdapter>)> {
    let on_path = |name: &str| {
        std::env::var_os("PATH").and_then(|path| {
            std::env::split_paths(&path)
                .map(|dir| dir.join(name))
                .find(|candidate| candidate.is_file())
        })
    };
    let mut adapters: Vec<(&'static str, Arc<dyn HarnessAdapter>)> = Vec::new();
    if let Some(program) = on_path("claude") {
        adapters.push(("claude_code", Arc::new(ClaudeCode::new(program))));
    }
    if let Some(program) = on_path("codex") {
        adapters.push(("codex", Arc::new(Codex::new(program))));
    }
    if let Some(program) = on_path("omp") {
        adapters.push(("oh_my_pi", Arc::new(Omp::new(program))));
    }
    adapters
}

/// Session sync and checkpoints over the worker endpoints, authenticated with the worker's key.
/// `None` before the worker is registered; `Worker::load` then reports why.
fn session_remote(dir: &StateDir) -> Option<Arc<dyn SessionRemote>> {
    let state = dir.load().ok()??;
    let key = dir.load_key(state.key_store).ok()?;
    let api = Api::new(&state.server_url).ok()?;
    Some(Arc::new(ApiRemote::signed(api, state, key)))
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
        WorkerCommand::Enroll {
            server,
            token_file,
            key_store,
        } => {
            let token = match token_file {
                Some(path) => match std::fs::read_to_string(&path) {
                    Ok(token) => token,
                    Err(error) => return fail(&format!("{}: {error}", path.display())),
                },
                None => match std::env::var(ENROLLMENT_TOKEN_ENV) {
                    Ok(token) => token,
                    Err(_) => {
                        return fail(&format!(
                            "pass --token-file or set {ENROLLMENT_TOKEN_ENV} to the enrollment token"
                        ));
                    }
                },
            };
            let key_store = key_store.map_or_else(KeyStore::platform_default, KeyStore::from);
            match enroll(&server, &dir, key_store, &token).await {
                Ok(state) => {
                    println!("Enrolled as worker {}.", state.worker_id);
                    println!("Start it with: gremlet worker run");
                    ExitCode::SUCCESS
                }
                Err(error) => fail(&error.to_string()),
            }
        }
        WorkerCommand::Run {
            reconnect_min_ms,
            reconnect_max_ms,
            max_attempts,
            stub_harness,
            stub_script,
            web_fetch_allow_private,
            runtime,
        } => {
            let container = runtime.container();
            if container.is_some() && !cfg!(target_os = "linux") {
                return fail("the container runtime runs on Linux only; use --runtime host here");
            }
            if let Some(config) = &container
                && let Err(error) = probe_docker(config).await
            {
                return fail(&error.to_string());
            }
            let options = RunOptions {
                reconnect_min: Duration::from_millis(reconnect_min_ms),
                reconnect_max: Duration::from_millis(reconnect_max_ms),
            };
            let stub = stub_harness.zip(stub_script);
            let accounts = accounts(dir.path(), stub.clone());
            let sessions = session_remote(&dir);
            let web_fetch = WebFetchSettings {
                allow_private: web_fetch_allow_private,
                platform: dir
                    .load()
                    .ok()
                    .flatten()
                    .and_then(|state| state.server_url.parse().ok()),
                ..WebFetchSettings::default()
            };
            let supervisor = match supervisor(dir.path(), stub, sessions, container, web_fetch) {
                Ok(supervisor) => supervisor,
                Err(error) => return fail(&error),
            };
            let accounts = accounts.with_workspaces(Arc::new(supervisor.clone()));
            let worker = match Worker::load(dir, options) {
                Ok(worker) => worker
                    .with_supervisor(supervisor)
                    .with_accounts(accounts)
                    .with_max_attempts(max_attempts),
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
                match running(&dir).await {
                    Ok(Some(snapshot)) => print_running(&snapshot),
                    Ok(None) => println!("Running:      no"),
                    Err(error) => println!("Running:      unknown ({error})"),
                }
                ExitCode::SUCCESS
            }
            Ok(None) => fail("this machine is not paired; run `gremlet worker pair`"),
            Err(error) => fail(&error.to_string()),
        },
        WorkerCommand::Pause => {
            control(
                &dir,
                "Paused",
                |mut client| async move { client.pause().await },
            )
            .await
        }
        WorkerCommand::Resume => {
            control(&dir, "Resumed", |mut client| async move {
                client.resume().await
            })
            .await
        }
        WorkerCommand::Drain => {
            control(&dir, "Draining", |mut client| async move {
                client.drain().await
            })
            .await
        }
        WorkerCommand::Stop => {
            control(
                &dir,
                "Stopping",
                |mut client| async move { client.stop().await },
            )
            .await
        }
        WorkerCommand::Doctor { runtime } => {
            let mut checks = doctor(&dir).await;
            checks.extend(doctor_runtime(&dir, runtime.container().as_ref()).await);
            for check in &checks {
                let mark = match check.outcome {
                    Outcome::Pass => "ok  ",
                    Outcome::Warn => "warn",
                    Outcome::Fail => "FAIL",
                    Outcome::Skip => "skip",
                };
                println!("{mark}  {:<16} {}", check.name, check.detail);
                if let Some(fix) = &check.fix {
                    println!("      {:<16} fix: {fix}", "");
                }
            }
            if checks.iter().any(|check| check.outcome == Outcome::Fail) {
                ExitCode::FAILURE
            } else {
                ExitCode::SUCCESS
            }
        }
        WorkerCommand::Checkout(command) => checkout(dir.path(), command).await,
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

async fn checkout(root: &Path, command: CheckoutCommand) -> ExitCode {
    match command {
        CheckoutCommand::Add { path, url } => {
            match register_checkout(root, &path, url.as_deref()).await {
                Ok(registered) => {
                    println!(
                        "The worker may use {} for {}.",
                        registered.path.display(),
                        registered.url
                    );
                    ExitCode::SUCCESS
                }
                Err(error) => fail(&error.to_string()),
            }
        }
        CheckoutCommand::List => {
            for registered in registered_checkouts(root) {
                println!("{}  {}", registered.path.display(), registered.url);
            }
            ExitCode::SUCCESS
        }
        CheckoutCommand::Remove { path } => match unregister_checkout(root, &path) {
            Ok(true) => {
                println!("The worker no longer uses {}.", path.display());
                ExitCode::SUCCESS
            }
            Ok(false) => fail(&format!("{} is not registered", path.display())),
            Err(error) => fail(&error.to_string()),
        },
    }
}

/// The running worker's state, or None when no process runs it.
async fn running(dir: &StateDir) -> Result<Option<Snapshot>, ControlError> {
    let mut client = match ControlClient::connect(dir).await {
        Ok(client) => client,
        Err(ControlError::NotRunning) => return Ok(None),
        Err(error) => return Err(error),
    };
    client.status().await.map(Some)
}

fn print_running(snapshot: &Snapshot) {
    let connection = match &snapshot.status {
        Status::Connected { connection_id } => format!("connected ({connection_id})"),
        Status::Connecting => "connecting".to_owned(),
        Status::Disconnected => "disconnected, reconnecting".to_owned(),
    };
    println!("Running:      yes, process {}", snapshot.pid);
    println!("Connection:   {connection}");
    println!("Availability: {}", snapshot.availability.as_str());
}

/// Send one request to the running worker and print its state.
async fn control<F, Fut>(dir: &StateDir, done: &str, request: F) -> ExitCode
where
    F: FnOnce(ControlClient) -> Fut,
    Fut: std::future::Future<Output = Result<Snapshot, ControlError>>,
{
    let client = match ControlClient::connect(dir).await {
        Ok(client) => client,
        Err(ControlError::NotRunning) => {
            return fail("no process is running this worker; start it with `gremlet worker run`");
        }
        Err(error) => return fail(&error.to_string()),
    };
    match request(client).await {
        Ok(snapshot) => {
            println!("{done}: worker {}.", snapshot.worker_id);
            print_running(&snapshot);
            ExitCode::SUCCESS
        }
        Err(error) => fail(&error.to_string()),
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
