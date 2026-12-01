//! The container runtime (architecture section 7.3, ADR-0039): every harness process and every
//! background command runs in a container of its own, started with `docker run` over the
//! workspace's directory and removed when the process exits.
//!
//! A container sees exactly:
//!
//! - the workspace at `/workspace`, read-write;
//! - the workspace's own home at `/home/gremlet` (`<root>/meta/<workspace>/home`), read-write, so
//!   what an agent installs in user space stays for the issue's next runs and its background
//!   commands;
//! - the workspace's run directory (`<root>/meta/<workspace>`) and its toolset socket, at the
//!   paths the worker uses for them;
//! - for the harness launch of an attempt only, the harness's login as the worker resolved it,
//!   read-write: at the container user's standard location when it is in the host user's home
//!   (`~/.claude` at `/home/gremlet/.claude`), at its own path otherwise, and the target of each
//!   link in it at the target's own path, so that the link resolves (D70); on the organization's
//!   key, without the links' targets and with the login files covered by an empty read-only
//!   file; a background command is started without it;
//! - the program, and the files the launch names outside the host's home directory, read-only,
//!   at the same paths.
//!
//! A mount point inside another mounted directory, such as a login home under `/home/gremlet`,
//! is created by the worker as its own user before the start, so that Docker leaves nothing
//! root-owned in the worker's directories.
//!
//! Nothing else of the host: not its home directory, not the Docker socket, not the worker's
//! state, not another workspace. Processes run as the worker's own user ID with every capability
//! dropped and `no-new-privileges`, under the CPU, memory, and process limits of the worker's
//! configuration, on a bridge network of their own with traffic between containers off.
//! Codex CLI's sandbox needs user namespaces: with [`CodexSandbox::Namespaces`] a Codex launch
//! gets Docker's seccomp profile and masked paths relaxed; with [`CodexSandbox::Container`] Codex runs
//! with its sandbox off and the container is the only boundary (section 3.8).
//!
//! The Docker command line is driven with machine formats only (`--format json` and exit
//! codes), and a missing `docker` command, a daemon that does not answer, and a missing image are
//! told apart ([`DockerError`]).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use async_trait::async_trait;
use gremlet_harness::confine::Confinement;
use gremlet_harness::{
    AccountHome, ChildProcess, Credential, Error, ExitStatus, IsolationLevel, ProcessSpec, Result,
    Signal, WorkspaceHandle, WorkspacePaths, WorkspaceRuntime, WorkspaceSpec,
};
use serde_json::Value;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::OnceCell;

/// The workspace base image built from `deploy/docker/workspace`.
pub const IMAGE: &str = "gremlet-workspace:local";
/// The bridge network workspace containers are attached to.
pub const NETWORK: &str = "gremlet-workspaces";
/// The default network's Linux interface, which the operator's firewall rule names.
const BRIDGE_OPTION: &str = "com.docker.network.bridge.name=gremlet-ws0";
/// The workspace as every process sees it, on every worker (section 6.7).
pub const WORKSPACE_PATH: &str = "/workspace";
/// The workspace's own home inside its containers.
pub const HOME_PATH: &str = "/home/gremlet";
const CONTAINER_PATH: &str =
    "/home/gremlet/.local/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin";
/// Programs under these paths come from the image, not from the host.
const IMAGE_DIRS: &[&str] = &["/bin", "/sbin", "/usr", "/lib", "/lib64", "/etc"];
/// Never mounted, whatever a launch names.
const DOCKER_SOCKETS: &[&str] = &["/var/run/docker.sock", "/run/docker.sock"];
/// What covers a login file a run must not read: empty, and read-only where it is mounted.
const EMPTY_FILE: &str = "/dev/null";
/// What the `docker` command itself needs of the worker's environment.
const CLIENT_ENV: &[&str] = &[
    "PATH",
    "HOME",
    "DOCKER_HOST",
    "DOCKER_CONTEXT",
    "DOCKER_CONFIG",
    "DOCKER_CERT_PATH",
    "DOCKER_TLS_VERIFY",
    "XDG_RUNTIME_DIR",
];
/// Variables passed on the command line; every other value reaches the container through the
/// `docker` command's own environment, so that it never shows in a process list.
const PLAIN_ENV: &[&str] = &["PATH", "HOME", "LANG", "TINI_KILL_PROCESS_GROUP"];
/// The variable the Codex adapter sets to the account home.
const CODEX_HOME: &str = "CODEX_HOME";

/// How Codex CLI's own sandbox runs in a container (section 3.8). A worker setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CodexSandbox {
    /// Codex's sandbox on: its containers get user namespaces (Docker's seccomp profile and
    /// masked paths relaxed for Codex launches only). The default.
    #[default]
    Namespaces,
    /// Codex's sandbox off (`danger-full-access`): the container is the only boundary.
    Container,
}

impl std::str::FromStr for CodexSandbox {
    type Err = String;

    fn from_str(value: &str) -> std::result::Result<Self, Self::Err> {
        match value {
            "namespaces" => Ok(Self::Namespaces),
            "container" => Ok(Self::Container),
            other => Err(format!(
                "codex sandbox {other:?}: expected namespaces or container"
            )),
        }
    }
}

/// The compute one container may use (WRK-7). `None` leaves Docker's default.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ContainerLimits {
    /// CPUs, such as 1.5.
    pub cpus: Option<f64>,
    /// Memory in bytes; swap is not added on top.
    pub memory_bytes: Option<u64>,
    /// Processes and threads.
    pub pids: Option<u32>,
}

/// The container runtime's part of the worker's configuration.
#[derive(Debug, Clone, PartialEq)]
pub struct ContainerConfig {
    /// The `docker` command.
    pub docker: PathBuf,
    /// The image processes start in.
    pub image: String,
    /// The bridge network containers are attached to; made when missing.
    pub network: String,
    pub limits: ContainerLimits,
    pub codex_sandbox: CodexSandbox,
}

impl Default for ContainerConfig {
    fn default() -> Self {
        Self {
            docker: PathBuf::from("docker"),
            image: IMAGE.to_owned(),
            network: NETWORK.to_owned(),
            limits: ContainerLimits {
                cpus: Some(2.0),
                memory_bytes: Some(4 * 1024 * 1024 * 1024),
                pids: Some(1024),
            },
            codex_sandbox: CodexSandbox::default(),
        }
    }
}

/// Why the container runtime cannot start a process.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DockerError {
    #[error("docker_missing: the docker command {command} could not be started: {detail}")]
    Missing { command: String, detail: String },
    #[error("docker_daemon_down: the Docker daemon does not answer: {0}")]
    DaemonDown(String),
    #[error(
        "docker_image_missing: the image {0} is not on this machine; build it with `docker build -t {0} deploy/docker/workspace`"
    )]
    ImageMissing(String),
    #[error("docker: {0}")]
    Failed(String),
}

impl DockerError {
    /// The error's name, as the doctor and the logs show it.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Missing { .. } => "docker_missing",
            Self::DaemonDown(_) => "docker_daemon_down",
            Self::ImageMissing(_) => "docker_image_missing",
            Self::Failed(_) => "docker_failed",
        }
    }
}

/// The `docker` command with only the environment it needs.
fn docker(
    config: &ContainerConfig,
    client_env: &BTreeMap<String, String>,
) -> tokio::process::Command {
    let mut command = tokio::process::Command::new(&config.docker);
    command
        .env_clear()
        .envs(client_env)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    command
}

fn client_env() -> BTreeMap<String, String> {
    CLIENT_ENV
        .iter()
        .filter_map(|name| {
            std::env::var(name)
                .ok()
                .map(|value| ((*name).to_owned(), value))
        })
        .collect()
}

fn first_line(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes)
        .lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("no output")
        .trim()
        .to_owned()
}

async fn output(
    config: &ContainerConfig,
    client_env: &BTreeMap<String, String>,
    args: &[&str],
) -> std::result::Result<std::process::Output, DockerError> {
    docker(config, client_env)
        .args(args)
        .output()
        .await
        .map_err(|error| DockerError::Missing {
            command: config.docker.display().to_string(),
            detail: error.to_string(),
        })
}

/// Check that Docker can start this configuration's containers: the command runs, the daemon
/// answers, and the image is here. Makes the network when it is missing.
pub async fn probe(config: &ContainerConfig) -> std::result::Result<(), DockerError> {
    probe_with(config, &client_env()).await
}

async fn probe_with(
    config: &ContainerConfig,
    client_env: &BTreeMap<String, String>,
) -> std::result::Result<(), DockerError> {
    let version = output(config, client_env, &["version", "--format", "json"]).await?;
    let parsed: Value = serde_json::from_slice(&version.stdout).unwrap_or(Value::Null);
    if !version.status.success() || parsed["Server"].is_null() {
        return Err(DockerError::DaemonDown(first_line(&version.stderr)));
    }
    let image = output(
        config,
        client_env,
        &["image", "inspect", "--format", "json", &config.image],
    )
    .await?;
    if !image.status.success() {
        return Err(DockerError::ImageMissing(config.image.clone()));
    }
    let network = [
        "network",
        "inspect",
        "--format",
        "json",
        config.network.as_str(),
    ];
    if output(config, client_env, &network).await?.status.success() {
        return Ok(());
    }
    let mut create = vec![
        "network",
        "create",
        "--driver",
        "bridge",
        "--opt",
        "com.docker.network.bridge.enable_icc=false",
        "--label",
        "gremlet.network=workspaces",
    ];
    if config.network == NETWORK {
        create.extend(["--opt", BRIDGE_OPTION]);
    }
    create.push(&config.network);
    let created = output(config, client_env, &create).await?;
    if created.status.success() || output(config, client_env, &network).await?.status.success() {
        return Ok(());
    }
    Err(DockerError::Failed(format!(
        "create the network {}: {}",
        config.network,
        first_line(&created.stderr)
    )))
}

/// Which of `targets` a process in a workspace container can open a TCP connection to, each
/// tried for two seconds: what the doctor warns about (section 7.3).
pub async fn reachable(
    config: &ContainerConfig,
    targets: &[std::net::SocketAddr],
) -> std::result::Result<Vec<std::net::SocketAddr>, DockerError> {
    let client_env = client_env();
    probe_with(config, &client_env).await?;
    let script = r#"for target in "$@"; do host="${target%:*}"; host="${host#[}"; host="${host%]}"; if nc -z -w 2 "$host" "${target##*:}" 2>/dev/null; then echo "$target"; fi; done"#;
    let mut args: Vec<String> = [
        "run",
        "--rm",
        "--pull",
        "never",
        "--log-driver",
        "none",
        "--cap-drop",
        "ALL",
        "--security-opt",
        "no-new-privileges=true",
        "--network",
        &config.network,
        &config.image,
        "sh",
        "-c",
        script,
        "sh",
    ]
    .map(str::to_owned)
    .to_vec();
    args.extend(targets.iter().map(ToString::to_string));
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let ran = output(config, &client_env, &args).await?;
    if !ran.status.success() {
        return Err(DockerError::Failed(first_line(&ran.stderr)));
    }
    Ok(String::from_utf8_lossy(&ran.stdout)
        .lines()
        .filter_map(|line| line.trim().parse().ok())
        .collect())
}

/// The confinement of a harness whose own sandbox is off in a container: the container is the
/// boundary, so the launch is unchanged and temporary files stay in the container's `/tmp`.
#[derive(Debug)]
pub struct ContainerConfinement;

impl Confinement for ContainerConfinement {
    fn read_only(&self) -> &[PathBuf] {
        &[]
    }

    fn scratch(&self) -> &Path {
        Path::new("/tmp")
    }

    fn wrap(&self, spec: ProcessSpec) -> Result<ProcessSpec> {
        Ok(spec)
    }
}

/// Workspaces are `<root>/ws/<key>` on the host, as with [`HostRuntime`](gremlet_harness::host::HostRuntime),
/// and every process runs in a container of its own.
#[derive(Debug)]
pub struct ContainerRuntime {
    root: PathBuf,
    shim: PathBuf,
    config: ContainerConfig,
    client_env: BTreeMap<String, String>,
    /// Labels every container of this worker, so that suspending a workspace finds its own.
    label: String,
    ready: OnceCell<()>,
    /// What each workspace's processes see read-only, by workspace key: its reader copies.
    read_only: std::sync::Mutex<BTreeMap<String, Vec<(PathBuf, PathBuf)>>>,
}

impl ContainerRuntime {
    /// Workspaces under `root`; `shim` is the toolset shim every harness process may start.
    pub fn new(
        root: impl Into<PathBuf>,
        shim: impl Into<PathBuf>,
        config: ContainerConfig,
    ) -> Self {
        let root = root.into();
        let label = {
            use sha2::{Digest as _, Sha256};
            let digest = Sha256::digest(root.display().to_string().as_bytes());
            digest[..6].iter().map(|b| format!("{b:02x}")).collect()
        };
        Self {
            root,
            shim: shim.into(),
            config,
            client_env: client_env(),
            label,
            ready: OnceCell::new(),
            read_only: std::sync::Mutex::default(),
        }
    }

    pub fn config(&self) -> &ContainerConfig {
        &self.config
    }

    fn dir(&self, key: &str) -> PathBuf {
        self.root.join("ws").join(key)
    }

    fn meta(&self, key: &str) -> PathBuf {
        self.root.join("meta").join(key)
    }

    /// Adds the workspace's read-only binds to `mounts`.
    fn bind_shared(&self, key: &str, mounts: &mut Mounts) {
        let read_only = self
            .read_only
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for (source, target) in read_only.get(key).into_iter().flatten() {
            mounts.bind(source, &Path::new(WORKSPACE_PATH).join(target), true);
        }
    }

    async fn ready(&self) -> Result<()> {
        self.ready
            .get_or_try_init(|| async { probe_with(&self.config, &self.client_env).await })
            .await
            .map(|_| ())
            .map_err(|error| Error::Invalid(error.to_string()))
    }

    /// The worker's user and group, as the owner of its root.
    fn user(&self) -> String {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt as _;
            if let Ok(metadata) = std::fs::metadata(&self.root) {
                return format!("{}:{}", metadata.uid(), metadata.gid());
            }
        }
        "1000:1000".to_owned()
    }

    /// The containers of a workspace that are still running.
    async fn running(&self, key: &str) -> Vec<String> {
        let Ok(listed) = output(
            &self.config,
            &self.client_env,
            &[
                "ps",
                "--no-trunc",
                "--format",
                "json",
                "--filter",
                &format!("label=gremlet.worker={}", self.label),
                "--filter",
                &format!("label=gremlet.workspace={key}"),
            ],
        )
        .await
        else {
            return Vec::new();
        };
        String::from_utf8_lossy(&listed.stdout)
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .filter_map(|row| row["ID"].as_str().map(str::to_owned))
            .collect()
    }
}

/// The bind mounts of one container, by target.
#[derive(Default)]
struct Mounts(BTreeMap<PathBuf, (PathBuf, bool)>);

impl Mounts {
    fn bind(&mut self, source: &Path, target: &Path, read_only: bool) {
        self.0
            .insert(target.to_path_buf(), (source.to_path_buf(), read_only));
    }

    /// Creates each missing mount point that lies inside another bound directory, as the worker's
    /// user: Docker would create it as root in the worker's directory, where the worker could not
    /// remove it when the workspace is destroyed. The path is walked one component at a time and
    /// a link is never followed: a component that is not a plain directory stops the walk, and the
    /// container resolves the rest inside itself.
    fn create_mount_points(&self) -> Result<()> {
        for (target, (source, _)) in &self.0 {
            let Some((outer, (outer_source, _))) = self
                .0
                .iter()
                .filter(|(other, _)| *other != target && target.starts_with(other))
                .max_by_key(|(other, _)| other.components().count())
            else {
                continue;
            };
            let Ok(rest) = target.strip_prefix(outer) else {
                continue;
            };
            if !outer_source.is_dir() {
                continue;
            }
            let mut point = outer_source.clone();
            let mut components = rest.components().peekable();
            while let Some(component) = components.next() {
                let std::path::Component::Normal(name) = component else {
                    break;
                };
                point.push(name);
                let made = match std::fs::symlink_metadata(&point) {
                    Ok(meta) if meta.is_dir() => continue,
                    Ok(_) => break,
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                        if components.peek().is_none() && !source.is_dir() {
                            std::fs::OpenOptions::new()
                                .write(true)
                                .create_new(true)
                                .open(&point)
                                .map(drop)
                        } else {
                            std::fs::create_dir(&point)
                        }
                    }
                    Err(error) => Err(error),
                };
                made.map_err(|source| Error::Io {
                    context: format!("create the mount point {}", point.display()),
                    source,
                })?;
            }
        }
        Ok(())
    }

    fn args(&self) -> Result<Vec<String>> {
        let mut args = Vec::new();
        for (target, (source, read_only)) in &self.0 {
            for path in [source, target] {
                if path
                    .to_str()
                    .is_none_or(|p| p.contains('"') || p.contains('\n'))
                {
                    return Err(Error::Invalid(format!(
                        "{} cannot be mounted into a container",
                        path.display()
                    )));
                }
            }
            let mut mount = format!(
                "type=bind,\"source={}\",\"target={}\"",
                source.display(),
                target.display()
            );
            if *read_only {
                mount.push_str(",readonly");
            }
            args.extend(["--mount".to_owned(), mount]);
        }
        Ok(args)
    }
}

impl ContainerRuntime {
    fn container_name(&self) -> String {
        format!("gremlet-{}-{}", self.label, uuid::Uuid::now_v7().simple())
    }

    /// The `docker run` arguments every container of a workspace starts with, up to its
    /// mounts: removed on exit, labelled with the worker and the workspace, as the worker's
    /// user with every capability dropped, on the workspaces' network, within the limits.
    fn run_args(&self, name: &str, key: &str, workdir: &str) -> Vec<String> {
        let mut args: Vec<String> = [
            "run",
            "--rm",
            "--interactive",
            "--init",
            "--pull",
            "never",
            "--log-driver",
            "none",
            "--name",
            name,
            "--label",
            &format!("gremlet.worker={}", self.label),
            "--label",
            &format!("gremlet.workspace={key}"),
            "--user",
            &self.user(),
            "--cap-drop",
            "ALL",
            "--security-opt",
            "no-new-privileges=true",
            "--network",
            &self.config.network,
            "--workdir",
            workdir,
        ]
        .map(str::to_owned)
        .to_vec();
        let limits = self.config.limits;
        if let Some(cpus) = limits.cpus {
            args.extend(["--cpus".to_owned(), cpus.to_string()]);
        }
        if let Some(memory) = limits.memory_bytes {
            args.extend([
                "--memory".to_owned(),
                memory.to_string(),
                "--memory-swap".to_owned(),
                memory.to_string(),
            ]);
        }
        if let Some(pids) = limits.pids {
            args.extend(["--pids-limit".to_owned(), pids.to_string()]);
        }
        args
    }

    /// What a path a launch names becomes in the container: a path in the workspace moves under
    /// [`WORKSPACE_PATH`] and a path in the login to where the login is mounted; a file outside
    /// the worker's root and the host's home is mounted at the same path; anything else is passed
    /// as it is and not mounted.
    fn named(
        &self,
        value: &str,
        workspace: &Path,
        key: &str,
        login: &[(PathBuf, PathBuf)],
        mounts: &mut Mounts,
    ) -> String {
        let path = Path::new(value);
        if !path.is_absolute() {
            return value.to_owned();
        }
        let moved = std::iter::once((workspace, Path::new(WORKSPACE_PATH))).chain(
            login
                .iter()
                .map(|(source, target)| (source.as_path(), target.as_path())),
        );
        for (source, target) in moved {
            if let Ok(rest) = path.strip_prefix(source) {
                return target.join(rest).display().to_string();
            }
        }
        if DOCKER_SOCKETS.iter().any(|socket| path.starts_with(socket)) || !path.exists() {
            return value.to_owned();
        }
        if path.starts_with(self.meta(key)) || path.starts_with(&self.root) {
            return value.to_owned();
        }
        let host_home = std::env::var_os("HOME").map(PathBuf::from);
        let in_image = IMAGE_DIRS.iter().any(|dir| path.starts_with(dir));
        if path.is_file() && !in_image && host_home.is_none_or(|home| !path.starts_with(home)) {
            mounts.bind(path, path, true);
        }
        value.to_owned()
    }

    /// Starts `cmd` in a container of its own that also has the `login` mounts.
    async fn start(
        &self,
        ws: &WorkspaceHandle,
        cmd: ProcessSpec,
        login: &Login,
    ) -> Result<Box<dyn ChildProcess>> {
        self.ready().await?;
        let workspace = self.dir(&ws.key);
        let meta = self.meta(&ws.key);
        let home = meta.join("home");
        tokio::fs::create_dir_all(&home)
            .await
            .map_err(|source| Error::Io {
                context: format!("create {}", home.display()),
                source,
            })?;
        let mut mounts = Mounts::default();
        mounts.bind(&workspace, Path::new(WORKSPACE_PATH), false);
        for (source, target) in &login.mounts {
            mounts.bind(source, target, false);
        }
        for (file, hidden) in &login.hidden {
            if std::fs::symlink_metadata(file).is_ok_and(|meta| meta.is_file()) {
                mounts.bind(Path::new(EMPTY_FILE), hidden, true);
            }
        }
        mounts.bind(&home, Path::new(HOME_PATH), false);
        mounts.bind(&meta, &meta, false);
        self.bind_shared(&ws.key, &mut mounts);
        let socket = crate::run::toolset_socket(&self.root, &ws.key);
        if socket.exists() {
            mounts.bind(&socket, &socket, false);
        }
        if self.shim.is_file() {
            mounts.bind(&self.shim, &self.shim, true);
        }
        let program = cmd.program.display().to_string();
        let in_image = IMAGE_DIRS.iter().any(|dir| cmd.program.starts_with(dir));
        if cmd.program.is_absolute() && cmd.program.is_file() && !in_image {
            mounts.bind(&cmd.program, &cmd.program, true);
        }
        let args: Vec<String> = cmd
            .args
            .iter()
            .map(|arg| self.named(arg, &workspace, &ws.key, &login.mounts, &mut mounts))
            .collect();
        let cwd = cmd.cwd.as_ref().map_or_else(
            || WORKSPACE_PATH.to_owned(),
            |cwd| {
                self.named(
                    &cwd.display().to_string(),
                    &workspace,
                    &ws.key,
                    &login.mounts,
                    &mut mounts,
                )
            },
        );
        let mut env: BTreeMap<String, String> = BTreeMap::from([
            ("PATH".to_owned(), CONTAINER_PATH.to_owned()),
            ("HOME".to_owned(), HOME_PATH.to_owned()),
            ("LANG".to_owned(), "C.UTF-8".to_owned()),
            ("TINI_KILL_PROCESS_GROUP".to_owned(), "1".to_owned()),
        ]);
        for (name, value) in &cmd.env {
            if name != "PATH" && name != "HOME" {
                env.insert(
                    name.clone(),
                    self.named(value, &workspace, &ws.key, &login.mounts, &mut mounts),
                );
            }
        }
        let codex = cmd.env.contains_key(CODEX_HOME);
        let name = self.container_name();
        let mut command = docker(&self.config, &self.client_env);
        command.stdin(Stdio::piped());
        command.args(self.run_args(&name, &ws.key, &cwd));
        if codex && self.config.codex_sandbox == CodexSandbox::Namespaces {
            command.args([
                "--security-opt",
                "seccomp=unconfined",
                "--security-opt",
                "systempaths=unconfined",
            ]);
        }
        mounts.create_mount_points()?;
        command.args(mounts.args()?);
        for (name, value) in &env {
            if PLAIN_ENV.contains(&name.as_str()) || CLIENT_ENV.contains(&name.as_str()) {
                command.args(["--env", &format!("{name}={value}")]);
            } else {
                command.args(["--env", name]).env(name, value);
            }
        }
        command.arg(&self.config.image).arg(&program).args(&args);
        let child = command.spawn().map_err(|error| {
            Error::Invalid(
                DockerError::Missing {
                    command: self.config.docker.display().to_string(),
                    detail: error.to_string(),
                }
                .to_string(),
            )
        })?;
        Ok(Box::new(ContainerChild {
            child,
            name,
            docker: self.config.docker.clone(),
            client_env: self.client_env.clone(),
            signalled: AtomicBool::new(false),
            exited: false,
        }))
    }
}

#[async_trait]
impl WorkspaceRuntime for ContainerRuntime {
    async fn ensure(&self, spec: &WorkspaceSpec) -> Result<WorkspaceHandle> {
        if spec.key.is_empty() || spec.key.contains(['/', '\\']) || spec.key.starts_with('.') {
            return Err(Error::Invalid(format!("workspace key {:?}", spec.key)));
        }
        self.ready().await?;
        for dir in [self.dir(&spec.key), self.meta(&spec.key).join("home")] {
            tokio::fs::create_dir_all(&dir)
                .await
                .map_err(|source| Error::Io {
                    context: format!("create {}", dir.display()),
                    source,
                })?;
        }
        Ok(WorkspaceHandle {
            key: spec.key.clone(),
        })
    }

    async fn spawn(&self, ws: &WorkspaceHandle, cmd: ProcessSpec) -> Result<Box<dyn ChildProcess>> {
        self.start(ws, cmd, &Login::default()).await
    }

    fn paths(&self, ws: &WorkspaceHandle) -> WorkspacePaths {
        WorkspacePaths {
            inside: PathBuf::from(WORKSPACE_PATH),
            outside: self.dir(&ws.key),
        }
    }

    async fn suspend(&self, ws: &WorkspaceHandle) -> Result<()> {
        let running = self.running(&ws.key).await;
        if running.is_empty() {
            return Ok(());
        }
        let mut args = vec!["kill".to_owned()];
        args.extend(running);
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        output(&self.config, &self.client_env, &args)
            .await
            .map(drop)
            .map_err(|error| Error::Invalid(error.to_string()))
    }

    async fn destroy(&self, ws: &WorkspaceHandle) -> Result<()> {
        self.suspend(ws).await?;
        self.bind_read_only(ws, &[]);
        for dir in [self.dir(&ws.key), self.meta(&ws.key).join("home")] {
            match tokio::fs::remove_dir_all(&dir).await {
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                other => other.map_err(|source| Error::Io {
                    context: format!("remove {}", dir.display()),
                    source,
                })?,
            }
        }
        Ok(())
    }

    fn isolation(&self) -> IsolationLevel {
        IsolationLevel::Container
    }

    fn bind_read_only(&self, ws: &WorkspaceHandle, binds: &[(PathBuf, PathBuf)]) -> bool {
        let mut read_only = self
            .read_only
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if binds.is_empty() {
            read_only.remove(&ws.key);
        } else {
            read_only.insert(ws.key.clone(), binds.to_vec());
        }
        true
    }

    /// `docker run --tty` of a shell in a container of its own from the workspace's image, over
    /// the workspace and its own home only: no account home, no toolset socket, no run
    /// directory, and no environment beyond what the image sets.
    fn shell(&self, ws: &WorkspaceHandle, dir: &Path) -> Option<ProcessSpec> {
        let mut mounts = Mounts::default();
        mounts.bind(dir, Path::new(WORKSPACE_PATH), false);
        mounts.bind(
            &self.meta(&ws.key).join("home"),
            Path::new(HOME_PATH),
            false,
        );
        if dir == self.dir(&ws.key) {
            self.bind_shared(&ws.key, &mut mounts);
            mounts.create_mount_points().ok()?;
        }
        let mut args = self.run_args(&self.container_name(), &ws.key, WORKSPACE_PATH);
        args.push("--tty".to_owned());
        args.extend(mounts.args().ok()?);
        for (name, value) in [
            ("PATH", CONTAINER_PATH),
            ("HOME", HOME_PATH),
            ("LANG", "C.UTF-8"),
            ("TERM", "xterm-256color"),
        ] {
            args.extend(["--env".to_owned(), format!("{name}={value}")]);
        }
        args.extend([
            self.config.image.clone(),
            "bash".to_owned(),
            "-i".to_owned(),
        ]);
        Some(ProcessSpec {
            program: self.config.docker.clone(),
            args,
            env: self.client_env.clone(),
            cwd: None,
        })
    }

    fn for_attempt(
        self: Arc<Self>,
        home: &AccountHome,
        login_files: &[&str],
    ) -> Option<Arc<dyn WorkspaceRuntime>> {
        let uses_login = matches!(home.credential, Credential::Subscription { .. });
        Some(Arc::new(LoginRuntime {
            runtime: self,
            login: login_mounts(
                &home.dir,
                std::env::var_os("HOME").map(PathBuf::from).as_deref(),
                (!uses_login).then_some(login_files),
            ),
        }))
    }
}

/// The runtime of an attempt's harness: its processes see the harness's login home as well
/// (D70); a background command is started by the worker with the plain runtime and never does.
struct LoginRuntime {
    runtime: Arc<ContainerRuntime>,
    login: Login,
}

#[async_trait]
impl WorkspaceRuntime for LoginRuntime {
    async fn ensure(&self, spec: &WorkspaceSpec) -> Result<WorkspaceHandle> {
        self.runtime.ensure(spec).await
    }

    async fn spawn(&self, ws: &WorkspaceHandle, cmd: ProcessSpec) -> Result<Box<dyn ChildProcess>> {
        self.runtime.start(ws, cmd, &self.login).await
    }

    fn paths(&self, ws: &WorkspaceHandle) -> WorkspacePaths {
        self.runtime.paths(ws)
    }

    async fn suspend(&self, ws: &WorkspaceHandle) -> Result<()> {
        self.runtime.suspend(ws).await
    }

    async fn destroy(&self, ws: &WorkspaceHandle) -> Result<()> {
        self.runtime.destroy(ws).await
    }

    fn isolation(&self) -> IsolationLevel {
        self.runtime.isolation()
    }

    fn bind_read_only(&self, ws: &WorkspaceHandle, binds: &[(PathBuf, PathBuf)]) -> bool {
        self.runtime.bind_read_only(ws, binds)
    }
}

/// A harness's login home in a container.
#[derive(Debug, Default, PartialEq, Eq)]
struct Login {
    /// Host path and container path, mounted read-write.
    mounts: Vec<(PathBuf, PathBuf)>,
    /// Login files on the host and the container paths that cover them with an empty read-only
    /// file, while the file is there.
    hidden: Vec<(PathBuf, PathBuf)>,
}

/// Where a harness's login home is in the container (D70, ADR-0039), the one source of the login
/// mounts: the home as the worker resolved it, at the container user's standard location when it
/// is in the host user's home and at its own path otherwise. When the run uses the worker's login
/// (`hide` is `None`), also the target of each link directly in the home, at the target's own
/// path, so that the link resolves in the container as it does on the host. On the organization's
/// key such a link resolves to nothing, and each file `hide` names that is in the home is covered
/// with an empty read-only file, so that the run cannot read the login.
fn login_mounts(login: &Path, host_home: Option<&Path>, hide: Option<&[&str]>) -> Login {
    let target = host_home
        .and_then(|home| login.strip_prefix(home).ok())
        .filter(|rest| !rest.as_os_str().is_empty())
        .map_or_else(
            || login.to_path_buf(),
            |rest| Path::new(HOME_PATH).join(rest),
        );
    if let Some(names) = hide {
        let hidden = names
            .iter()
            .filter(|name| {
                std::fs::symlink_metadata(login.join(name)).is_ok_and(|meta| meta.is_file())
            })
            .map(|name| (login.join(name), target.join(name)))
            .collect();
        return Login {
            mounts: vec![(login.to_path_buf(), target)],
            hidden,
        };
    }
    let mut mounts = vec![(login.to_path_buf(), target)];
    for entry in std::fs::read_dir(login).into_iter().flatten().flatten() {
        let Ok(link) = std::fs::read_link(entry.path()) else {
            continue;
        };
        if link.is_absolute() && !link.starts_with(login) && link.exists() {
            mounts.push((link.clone(), link));
        }
    }
    Login {
        mounts,
        hidden: Vec::new(),
    }
}

/// A process in a container: the `docker run` client's standard streams are the process's.
struct ContainerChild {
    child: tokio::process::Child,
    name: String,
    docker: PathBuf,
    client_env: BTreeMap<String, String>,
    signalled: AtomicBool,
    exited: bool,
}

impl ContainerChild {
    /// Run a `docker` command about this container without waiting for it.
    fn detached(&self, args: &[&str]) -> Result<()> {
        let mut child = std::process::Command::new(&self.docker)
            .env_clear()
            .envs(&self.client_env)
            .args(args)
            .arg(&self.name)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|source| Error::Io {
                context: format!("start {}", self.docker.display()),
                source,
            })?;
        std::thread::spawn(move || child.wait());
        Ok(())
    }
}

#[async_trait]
impl ChildProcess for ContainerChild {
    fn take_stdin(&mut self) -> Option<Box<dyn AsyncWrite + Send + Unpin>> {
        self.child
            .stdin
            .take()
            .map(|s| Box::new(s) as Box<dyn AsyncWrite + Send + Unpin>)
    }

    fn take_stdout(&mut self) -> Option<Box<dyn AsyncRead + Send + Unpin>> {
        self.child
            .stdout
            .take()
            .map(|s| Box::new(s) as Box<dyn AsyncRead + Send + Unpin>)
    }

    fn take_stderr(&mut self) -> Option<Box<dyn AsyncRead + Send + Unpin>> {
        self.child
            .stderr
            .take()
            .map(|s| Box::new(s) as Box<dyn AsyncRead + Send + Unpin>)
    }

    /// The container's init passes the signal to the process's whole group.
    fn signal(&self, signal: Signal) -> Result<()> {
        self.signalled.store(true, Ordering::SeqCst);
        let name = match signal {
            Signal::Terminate => "TERM",
            Signal::Kill => "KILL",
        };
        self.detached(&["kill", "--signal", name])
    }

    async fn wait(&mut self) -> Result<ExitStatus> {
        let status = self.child.wait().await.map_err(|source| Error::Io {
            context: format!("wait for container {}", self.name),
            source,
        })?;
        self.exited = true;
        let code = status.code();
        let signalled = self.signalled.load(Ordering::SeqCst);
        Ok(ExitStatus {
            code: code.filter(|code| !(signalled && *code > 128)),
        })
    }
}

impl Drop for ContainerChild {
    fn drop(&mut self) {
        if !self.exited {
            let _ = self.detached(&["rm", "--force"]);
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    /// US-13.8, the command: a person's shell is a container of its own over the workspace and
    /// its home, from the workspace's image, hardened as a run's, with no account home, toolset
    /// socket, or run directory mounted and no environment beyond the shell's own.
    #[test]
    fn a_workspace_shell_is_a_container_over_the_workspace_without_a_login() {
        let root = tempfile::tempdir().unwrap();
        let config = ContainerConfig::default();
        let runtime = ContainerRuntime::new(root.path(), "/usr/local/bin/gremlet", config.clone());
        let dir = root.path().join("ws").join("iss_1");
        let spec = runtime
            .shell(
                &WorkspaceHandle {
                    key: "iss_1".into(),
                },
                &dir,
            )
            .unwrap();
        assert_eq!(spec.program, config.docker);
        assert_eq!(spec.env, runtime.client_env);
        let args = spec.args.join(" ");
        for expected in [
            "run --rm --interactive --init",
            "--cap-drop ALL",
            "--security-opt no-new-privileges=true",
            "--label gremlet.workspace=iss_1",
            "--workdir /workspace",
            " --tty ",
        ] {
            assert!(args.contains(expected), "{expected} in {args}");
        }
        let mounts: Vec<&String> = spec
            .args
            .iter()
            .zip(spec.args.iter().skip(1))
            .filter(|(flag, _)| *flag == "--mount")
            .map(|(_, mount)| mount)
            .collect();
        assert_eq!(
            mounts,
            [
                &format!(
                    "type=bind,\"source={}\",\"target={HOME_PATH}\"",
                    runtime.meta("iss_1").join("home").display()
                ),
                &format!(
                    "type=bind,\"source={}\",\"target={WORKSPACE_PATH}\"",
                    dir.display()
                ),
            ],
            "the workspace and the shell's home, nothing else"
        );
        let env: Vec<&String> = spec
            .args
            .iter()
            .zip(spec.args.iter().skip(1))
            .filter(|(flag, _)| *flag == "--env")
            .map(|(_, value)| value)
            .collect();
        assert_eq!(
            env,
            [
                &format!("PATH={CONTAINER_PATH}"),
                &format!("HOME={HOME_PATH}"),
                &"LANG=C.UTF-8".to_owned(),
                &"TERM=xterm-256color".to_owned(),
            ]
        );
        assert_eq!(
            spec.args[spec.args.len() - 3..],
            [config.image.clone(), "bash".to_owned(), "-i".to_owned()]
        );
    }

    #[test]
    fn mounts_are_quoted_and_marked_read_only() {
        let mut mounts = Mounts::default();
        mounts.bind(Path::new("/w/a,b"), Path::new("/workspace"), false);
        mounts.bind(Path::new("/bin/tool"), Path::new("/bin/tool"), true);
        assert_eq!(
            mounts.args().unwrap(),
            [
                "--mount",
                "type=bind,\"source=/bin/tool\",\"target=/bin/tool\",readonly",
                "--mount",
                "type=bind,\"source=/w/a,b\",\"target=/workspace\"",
            ]
        );
        mounts.bind(Path::new("/x\"y"), Path::new("/x"), true);
        assert!(mounts.args().is_err());
    }

    #[test]
    fn a_login_in_the_host_home_is_mounted_at_the_container_users_standard_location() {
        let home = tempfile::tempdir().unwrap();
        let claude = home.path().join(".claude");
        std::fs::create_dir_all(&claude).unwrap();
        assert_eq!(
            login_mounts(&claude, Some(home.path()), None).mounts,
            [(claude.clone(), Path::new(HOME_PATH).join(".claude"))]
        );
        let elsewhere = tempfile::tempdir().unwrap();
        let own = elsewhere.path().to_path_buf();
        assert_eq!(
            login_mounts(&own, Some(home.path()), None).mounts,
            [(own.clone(), own)]
        );
    }

    #[test]
    fn a_run_on_the_organizations_key_has_the_login_files_covered() {
        let home = tempfile::tempdir().unwrap();
        let claude = home.path().join(".claude");
        std::fs::create_dir_all(&claude).unwrap();
        std::fs::write(claude.join(".credentials.json"), "{}").unwrap();
        let hide = [".credentials.json", "absent.json"];
        assert_eq!(
            login_mounts(&claude, Some(home.path()), Some(&hide)),
            Login {
                mounts: vec![(claude.clone(), Path::new(HOME_PATH).join(".claude"))],
                hidden: vec![(
                    claude.join(".credentials.json"),
                    Path::new(HOME_PATH).join(".claude/.credentials.json")
                )],
            }
        );
        assert!(
            login_mounts(&claude, Some(home.path()), None)
                .hidden
                .is_empty()
        );
    }

    #[test]
    fn mount_points_inside_a_bound_directory_are_made_by_the_worker_without_following_links() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let login = dir.path().join("login");
        let elsewhere = dir.path().join("elsewhere");
        for path in [&home, &login, &elsewhere] {
            std::fs::create_dir_all(path).unwrap();
        }
        std::fs::write(login.join("file"), "x").unwrap();
        std::os::unix::fs::symlink(&elsewhere, home.join("link")).unwrap();
        let mut mounts = Mounts::default();
        mounts.bind(&home, Path::new(HOME_PATH), false);
        mounts.bind(&login, &Path::new(HOME_PATH).join("a/b/login"), false);
        mounts.bind(&login.join("file"), &Path::new(HOME_PATH).join("a/f"), true);
        mounts.bind(&login, &Path::new(HOME_PATH).join("link/inside"), false);
        mounts.bind(&login, Path::new("/elsewhere/login"), false);
        mounts.create_mount_points().unwrap();
        assert!(home.join("a/b/login").is_dir());
        assert!(home.join("a/f").is_file());
        assert!(
            std::fs::read_dir(&elsewhere).unwrap().next().is_none(),
            "a link in the bound directory is not followed"
        );
        mounts.create_mount_points().unwrap();
    }

    #[test]
    fn the_codex_sandbox_setting_parses() {
        assert_eq!("namespaces".parse(), Ok(CodexSandbox::Namespaces));
        assert_eq!("container".parse(), Ok(CodexSandbox::Container));
        assert!("off".parse::<CodexSandbox>().is_err());
    }
}
