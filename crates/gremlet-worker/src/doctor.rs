//! `gremlet worker doctor`: checks that a worker can run, each with one fix.

use std::time::{Duration, Instant, SystemTime};

use serde::Serialize;

use gremlet_proto::{PROTOCOL_VERSION, negotiate};

use crate::api::{Api, ApiError};
use crate::connection::Status;
use crate::container::{ContainerConfig, DockerError};
use crate::control::{ControlClient, ControlError, Snapshot};
use crate::state::{KeyStore, StateDir, WorkerState, fingerprint};

/// Skew above which the clock check warns, and above which it fails.
const CLOCK_WARN: Duration = Duration::from_secs(5);
const CLOCK_FAIL: Duration = Duration::from_secs(60);

/// How a check came out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// Fine.
    Pass,
    /// Works, but should be fixed.
    Warn,
    /// Stops the worker from running.
    Fail,
    /// Not checked because an earlier check failed.
    Skip,
}

/// One check of [`doctor`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Check {
    /// What was checked, such as `"server"`.
    pub name: &'static str,
    /// How it came out.
    pub outcome: Outcome,
    /// What was found.
    pub detail: String,
    /// The one thing to do about a warning or a failure.
    pub fix: Option<String>,
}

impl Check {
    fn pass(name: &'static str, detail: impl Into<String>) -> Self {
        Self {
            name,
            outcome: Outcome::Pass,
            detail: detail.into(),
            fix: None,
        }
    }

    fn warn(name: &'static str, detail: impl Into<String>, fix: impl Into<String>) -> Self {
        Self {
            name,
            outcome: Outcome::Warn,
            detail: detail.into(),
            fix: Some(fix.into()),
        }
    }

    fn fail(name: &'static str, detail: impl Into<String>, fix: impl Into<String>) -> Self {
        Self {
            name,
            outcome: Outcome::Fail,
            detail: detail.into(),
            fix: Some(fix.into()),
        }
    }

    fn skip(name: &'static str, because: &str) -> Self {
        Self {
            name,
            outcome: Outcome::Skip,
            detail: format!("not checked: {because}"),
            fix: None,
        }
    }
}

const REGISTER: &str = "register this machine with `gremlet worker pair --server <address>` or `gremlet worker enroll --server <address>`";
const REREGISTER: &str = "run `gremlet worker forget`, then register this machine again with `gremlet worker pair` or `gremlet worker enroll`";

/// The address every cloud's instance metadata service answers on.
const METADATA: std::net::SocketAddr = std::net::SocketAddr::new(
    std::net::IpAddr::V4(std::net::Ipv4Addr::new(169, 254, 169, 254)),
    80,
);

/// Check where attempts run (sections 7.2 and 7.3): `container` is the worker's container
/// configuration when it runs attempts in containers, `None` when it runs them on the host. A
/// worker the platform said is shared fails on the host, since it would refuse every run there.
/// In containers, Docker must answer with the image and network, and a warning names each
/// internal address a workspace container can reach: the instance metadata service, and the
/// platform's own address when it is a private one.
pub async fn runtime(dir: &StateDir, container: Option<&ContainerConfig>) -> Vec<Check> {
    let shared = dir.path().join(crate::run::SHARED_FILE).exists();
    let Some(config) = container else {
        return vec![if shared {
            Check::fail(
                "runtime",
                "this worker is shared, so it refuses every run on the host (host_runtime_shared)",
                "start it with `gremlet worker run --runtime container` on a Linux machine with Docker",
            )
        } else {
            Check::pass("runtime", "attempts run on the host (a personal worker)")
        }];
    };
    if !cfg!(target_os = "linux") {
        return vec![
            Check::fail(
                "runtime",
                "the container runtime runs on Linux only: it starts the host's harness binaries in Linux containers",
                "run this worker with --runtime host (a personal worker), or move it to a Linux machine with Docker",
            ),
            Check::skip(
                "network",
                "there are no workspace containers on this machine",
            ),
        ];
    }
    if let Err(error) = crate::container::probe(config).await {
        let fix = match &error {
            DockerError::Missing { .. } => {
                "install Docker Engine and put `docker` on PATH".to_owned()
            }
            DockerError::DaemonDown(_) => {
                "start the Docker daemon and let this user reach it".to_owned()
            }
            DockerError::ImageMissing(image) => {
                format!(
                    "build the workspace image: `docker build -t {image} deploy/docker/workspace`"
                )
            }
            DockerError::Failed(_) => {
                "run the failing docker command by hand to see why".to_owned()
            }
        };
        return vec![
            Check::fail("runtime", error.to_string(), fix),
            Check::skip("network", "Docker cannot start workspace containers"),
        ];
    }
    let runtime = Check::pass(
        "runtime",
        format!(
            "attempts run in containers from {} on the network {}{}",
            config.image,
            config.network,
            if shared { " (a shared worker)" } else { "" }
        ),
    );
    let mut targets = vec![METADATA];
    if let Ok(Some(state)) = dir.load() {
        targets.extend(private_addresses(&state.server_url).await);
    }
    let network = match crate::container::reachable(config, &targets).await {
        Ok(open) if open.is_empty() => Check::pass(
            "network",
            format!(
                "a workspace container reaches none of {}",
                targets
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        ),
        Ok(open) => Check::warn(
            "network",
            format!(
                "a workspace container can reach {}",
                open.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            format!(
                "drop traffic from the {} network to internal addresses with the DOCKER-USER rule in docs/architecture.md section 7.3",
                config.network
            ),
        ),
        Err(error) => Check::warn(
            "network",
            format!("could not test the network from a container: {error}"),
            "run `gremlet worker doctor` again once Docker can start containers",
        ),
    };
    vec![runtime, network]
}

/// The private addresses (RFC 1918, unique local, shared, link-local) the platform's URL
/// resolves to.
async fn private_addresses(server_url: &str) -> Vec<std::net::SocketAddr> {
    let Ok(url) = reqwest::Url::parse(server_url) else {
        return Vec::new();
    };
    let (Some(host), Some(port)) = (url.host_str(), url.port_or_known_default()) else {
        return Vec::new();
    };
    let host = host
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_owned();
    tokio::net::lookup_host((host.as_str(), port))
        .await
        .map(|addresses| {
            addresses
                .filter(|address| match address.ip() {
                    std::net::IpAddr::V4(ip) => {
                        ip.is_private()
                            || ip.is_link_local()
                            || (ip.octets()[0] == 100 && ip.octets()[1] & 0xc0 == 64)
                    }
                    std::net::IpAddr::V6(ip) => {
                        ip.segments()[0] & 0xfe00 == 0xfc00 || ip.segments()[0] & 0xffc0 == 0xfe80
                    }
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Check the state directory, the registration, the key, the lock, the server,
/// the instance, the clock, protocol compatibility, and whether the platform
/// accepts the key. Changes nothing and signs nothing: only the running worker
/// signs with its key, so whether the platform accepts it comes from that
/// worker over its control socket, and is skipped when no worker runs.
pub async fn doctor(dir: &StateDir) -> Vec<Check> {
    let mut checks = Vec::new();
    let skip_from = |checks: &mut Vec<Check>, names: &[&'static str], because: &str| {
        checks.extend(names.iter().map(|name| Check::skip(name, because)));
    };

    let directory = state_directory(dir);
    let missing = directory.outcome == Outcome::Fail && !dir.path().exists();
    checks.push(directory);
    if missing {
        skip_from(
            &mut checks,
            &[
                "registration",
                "key",
                "process",
                "server",
                "instance",
                "clock",
                "protocol",
                "authentication",
            ],
            "there is no state directory",
        );
        return checks;
    }

    let state = match dir.load() {
        Ok(Some(state)) => {
            checks.push(Check::pass(
                "registration",
                format!("worker {} of {}", state.worker_id, state.server_url),
            ));
            state
        }
        Ok(None) => {
            checks.push(Check::fail(
                "registration",
                "this machine is not registered",
                REGISTER,
            ));
            skip_from(
                &mut checks,
                &[
                    "key",
                    "process",
                    "server",
                    "instance",
                    "clock",
                    "protocol",
                    "authentication",
                ],
                "there is no registration",
            );
            return checks;
        }
        Err(error) => {
            checks.push(Check::fail("registration", error.to_string(), REREGISTER));
            skip_from(
                &mut checks,
                &[
                    "key",
                    "process",
                    "server",
                    "instance",
                    "clock",
                    "protocol",
                    "authentication",
                ],
                "the registration is unreadable",
            );
            return checks;
        }
    };

    let key_usable = match dir.signing_key(&state) {
        Ok((key, _)) if fingerprint(&key.verifying_key().to_bytes()) == state.key_fingerprint => {
            checks.push(key_permissions(dir, &state));
            true
        }
        Ok(_) => {
            checks.push(Check::fail(
                "key",
                "the private key does not match the registration's fingerprint",
                REREGISTER,
            ));
            false
        }
        Err(error) => {
            checks.push(Check::fail("key", error.to_string(), REREGISTER));
            false
        }
    };

    let (check, running) = process(dir).await;
    checks.push(check);

    let api = match Api::new(&state.server_url) {
        Ok(api) => api,
        Err(error) => {
            checks.push(Check::fail(
                "server",
                error.to_string(),
                "check the TLS setup of this machine",
            ));
            skip_from(
                &mut checks,
                &["instance", "clock", "protocol", "authentication"],
                "the server is unreachable",
            );
            return checks;
        }
    };
    let sent = SystemTime::now();
    let started = Instant::now();
    let info = match api.info().await {
        Ok(info) => info,
        Err(ApiError::Status { status: 404, .. }) => {
            checks.push(Check::fail(
                "server",
                format!("{} does not answer /worker/v1/info", state.server_url),
                "check that the address is the Gremlet platform and that it runs this worker's version or newer",
            ));
            skip_from(
                &mut checks,
                &["instance", "clock", "protocol", "authentication"],
                "the server is not a compatible platform",
            );
            return checks;
        }
        Err(error) => {
            checks.push(Check::fail(
                "server",
                error.to_string(),
                format!(
                    "check that {} is the platform's address and that this machine can reach it (network, proxy, firewall, DNS)",
                    state.server_url
                ),
            ));
            skip_from(
                &mut checks,
                &["instance", "clock", "protocol", "authentication"],
                "the server is unreachable",
            );
            return checks;
        }
    };
    let round_trip = started.elapsed();
    checks.push(Check::pass(
        "server",
        format!(
            "{} answered in {} ms",
            state.server_url,
            round_trip.as_millis()
        ),
    ));

    checks.push(if info.instance_id == state.instance_id {
        Check::pass("instance", format!("instance {}", info.instance_id))
    } else {
        Check::fail(
            "instance",
            format!(
                "registered with instance {}, but the server is instance {}",
                state.instance_id, info.instance_id
            ),
            REREGISTER,
        )
    });

    checks.push(clock(info.server_time, sent + round_trip / 2));
    checks.push(protocol(&info));

    checks.push(match running {
        _ if !key_usable => Check::skip("authentication", "the key is unusable"),
        None => Check::skip(
            "authentication",
            "no worker is running; only the running worker signs with its key, so `gremlet worker run` shows whether the platform accepts it",
        ),
        Some(snapshot) => match snapshot.status {
            Status::Connected { .. } => Check::pass(
                "authentication",
                format!(
                    "the worker in process {} is connected, so the platform accepts its key",
                    snapshot.pid
                ),
            ),
            Status::Connecting | Status::Disconnected => Check::warn(
                "authentication",
                format!(
                    "the worker in process {} is not connected to the platform",
                    snapshot.pid
                ),
                "read the worker's log for why the platform refused it; if it was revoked, register this machine again",
            ),
        },
    });
    checks
}

fn state_directory(dir: &StateDir) -> Check {
    let path = dir.path().display();
    let metadata = match std::fs::metadata(dir.path()) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Check::fail(
                "state directory",
                format!("{path} does not exist"),
                REGISTER,
            );
        }
        Err(error) => {
            return Check::fail(
                "state directory",
                format!("{path}: {error}"),
                "give this user access to the directory, or pass another one with --state-dir",
            );
        }
    };
    if !metadata.is_dir() {
        return Check::fail(
            "state directory",
            format!("{path} is not a directory"),
            "move the file away, or pass another directory with --state-dir",
        );
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = metadata.permissions().mode() & 0o777;
        if mode & 0o077 != 0 {
            return Check::fail(
                "state directory",
                format!("{path} has mode {mode:o}; other users can enter it"),
                format!("chmod 700 '{path}'"),
            );
        }
    }
    Check::pass("state directory", format!("{path}"))
}

fn key_permissions(dir: &StateDir, state: &WorkerState) -> Check {
    let detail = format!(
        "{} in the {:?} key store",
        state.key_fingerprint, state.key_store
    );
    #[cfg(unix)]
    if state.key_store == KeyStore::File {
        use std::os::unix::fs::PermissionsExt as _;
        let path = dir.path().join(crate::state::KEY_FILE_NAME);
        if let Ok(metadata) = std::fs::metadata(&path) {
            let mode = metadata.permissions().mode() & 0o777;
            if mode & 0o077 != 0 {
                return Check::fail(
                    "key",
                    format!(
                        "{} has mode {mode:o}; other users can read it",
                        path.display()
                    ),
                    format!("chmod 600 '{}'", path.display()),
                );
            }
        }
    }
    #[cfg(not(unix))]
    let _ = (dir, KeyStore::File);
    Check::pass("key", detail)
}

/// Whether a process runs this worker, and what it reports about itself.
async fn process(dir: &StateDir) -> (Check, Option<Snapshot>) {
    let check = match ControlClient::connect(dir).await {
        Ok(mut client) => match client.status().await {
            Ok(snapshot) => {
                let check = Check::pass(
                    "process",
                    format!(
                        "running in process {}: {}, {}",
                        snapshot.pid,
                        match snapshot.status {
                            Status::Connected { .. } => "connected",
                            Status::Connecting => "connecting",
                            Status::Disconnected => "disconnected",
                        },
                        snapshot.availability.as_str()
                    ),
                );
                return (check, Some(snapshot));
            }
            Err(error) => Check::warn(
                "process",
                format!("a worker process is running but its control socket failed: {error}"),
                "restart the worker",
            ),
        },
        Err(ControlError::NotRunning | ControlError::Unsupported) => match dir.lock() {
            Ok(Some(_)) => Check::pass("process", "no process is running this worker"),
            Ok(None) => Check::warn(
                "process",
                "another process holds the worker's lock but has no control socket",
                "stop that process (an older gremlet, or the desktop app) and start the worker again",
            ),
            Err(error) => Check::fail(
                "process",
                error.to_string(),
                "give this user write access to the state directory",
            ),
        },
        Err(error) => Check::warn("process", error.to_string(), "restart the worker"),
    };
    (check, None)
}

fn clock(server_time: Option<prost_types::Timestamp>, local: SystemTime) -> Check {
    let Some(server) = server_time.and_then(|at| SystemTime::try_from(at).ok()) else {
        return Check::skip("clock", "the server did not send its time");
    };
    let (skew, ahead) = match local.duration_since(server) {
        Ok(skew) => (skew, "ahead of"),
        Err(error) => (error.duration(), "behind"),
    };
    let detail = format!("{:.1} s {ahead} the server", skew.as_secs_f64());
    let fix = "turn on automatic time synchronization (NTP) on this machine";
    if skew > CLOCK_FAIL {
        Check::fail("clock", detail, fix)
    } else if skew > CLOCK_WARN {
        Check::warn("clock", detail, fix)
    } else {
        Check::pass("clock", detail)
    }
}

fn protocol(info: &gremlet_proto::v1::ServerInfo) -> Check {
    let ours = PROTOCOL_VERSION;
    let Some(theirs) = info.protocol else {
        return Check::fail(
            "protocol",
            "the server did not say which protocol it speaks",
            "upgrade the platform",
        );
    };
    if negotiate(ours, theirs).is_none() {
        let fix = if (theirs.major, theirs.minor) > (ours.major, ours.minor) {
            "upgrade this worker"
        } else {
            "upgrade the platform"
        };
        return Check::fail(
            "protocol",
            format!(
                "the platform speaks protocol {}.{}, this worker {}.{}",
                theirs.major, theirs.minor, ours.major, ours.minor
            ),
            fix,
        );
    }
    let version = parse_version(crate::VERSION);
    if parse_version(&info.min_worker_version) > version {
        return Check::fail(
            "protocol",
            format!(
                "the platform needs worker {} or newer; this is {}",
                info.min_worker_version,
                crate::VERSION
            ),
            format!("upgrade this worker to {}", info.recommended_worker_version),
        );
    }
    if parse_version(&info.recommended_worker_version) > version {
        return Check::warn(
            "protocol",
            format!(
                "the platform recommends worker {}; this is {}",
                info.recommended_worker_version,
                crate::VERSION
            ),
            format!("upgrade this worker to {}", info.recommended_worker_version),
        );
    }
    Check::pass(
        "protocol",
        format!(
            "protocol {}.{}, worker {}",
            theirs.major,
            theirs.minor,
            crate::VERSION
        ),
    )
}

/// The numeric part of a semantic version, ignoring pre-release and build
/// suffixes; missing parts are zero.
fn parse_version(text: &str) -> (u64, u64, u64) {
    let core = text.split(['-', '+']).next().unwrap_or_default();
    let mut parts = core.split('.').map(|part| part.parse().unwrap_or(0));
    (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_by_number() {
        assert!(parse_version("0.10.0") > parse_version("0.9.3"));
        assert_eq!(parse_version("1.2.3-beta.1"), (1, 2, 3));
        assert_eq!(parse_version("2"), (2, 0, 0));
    }

    #[test]
    fn clock_skew_is_judged_both_ways() {
        let now = SystemTime::now();
        assert_eq!(clock(Some(now.into()), now).outcome, Outcome::Pass);
        let behind = clock(Some((now + Duration::from_secs(30)).into()), now);
        assert_eq!(behind.outcome, Outcome::Warn);
        assert!(behind.detail.contains("behind"), "{}", behind.detail);
        let ahead = clock(Some(now.into()), now + Duration::from_secs(120));
        assert_eq!(ahead.outcome, Outcome::Fail);
        assert!(ahead.fix.is_some());
    }
}
