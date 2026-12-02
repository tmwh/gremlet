//! The container runtime (architecture section 7.3, ADR-0039) against Docker and the workspace
//! image, and against a stand-in for the docker command where the command line itself is what is
//! checked. Tests that need Docker run on Linux with the image built
//! (`docker build -t gremlet-workspace:local deploy/docker/workspace`); elsewhere they say they
//! were skipped, and they fail where `GREMLET_DOCKER_TESTS` is `required`, as `just test` sets it
//! on Linux with Docker.

#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use gremlet_harness::stub::StubAdapter;
use gremlet_harness::{
    AccountHome, Credential, ProcessSpec, Secret, WorkspaceHandle, WorkspaceRuntime, WorkspaceSpec,
};
use gremlet_proto::v1::{self, platform_frame, worker_frame};
use gremlet_worker::{
    CodexSandbox, ContainerConfig, ContainerLimits, ContainerRuntime, DockerError, HOME_PATH,
    Supervisor, SupervisorConfig, WORKSPACE_PATH, probe_docker,
};
use serde_json::Value;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::sync::mpsc;

const WAIT: Duration = Duration::from_secs(60);

/// Whether this machine can start workspace containers; says why not otherwise.
async fn docker(test: &str) -> bool {
    let why = if cfg!(target_os = "linux") {
        match probe_docker(&ContainerConfig::default()).await {
            Ok(()) => return true,
            Err(error) => error.to_string(),
        }
    } else {
        "the container runtime runs on Linux only".to_owned()
    };
    assert!(
        std::env::var("GREMLET_DOCKER_TESTS").as_deref() != Ok("required"),
        "{test} needs Docker: {why}"
    );
    eprintln!("SKIPPED {test}: {why}");
    false
}

/// A binary of this workspace, built once. `env` names a prebuilt one. Parallel test processes share
/// the target directory, and every cargo build writes the binary it reports again, even with
/// nothing to rebuild, while another process may be starting it. So they build under one lock and
/// start a copy that is replaced, by a rename, only when the binary changed.
fn binary(package: &str, bin: &str, env: &str, cell: &'static OnceLock<PathBuf>) -> &'static Path {
    cell.get_or_init(|| {
        if let Some(path) = std::env::var_os(env) {
            return PathBuf::from(path);
        }
        let shared = Path::new(env!("CARGO_TARGET_TMPDIR"));
        let lock = std::fs::File::create(shared.join("test-binaries.lock")).expect("the lock file");
        lock.lock().expect("the build lock");
        let output = std::process::Command::new(env!("CARGO"))
            .args([
                "build",
                "--locked",
                "-p",
                package,
                "--bin",
                bin,
                "--message-format=json",
            ])
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .stderr(Stdio::inherit())
            .output()
            .expect("cargo build runs");
        assert!(output.status.success(), "cargo build -p {package} failed");
        let built = String::from_utf8_lossy(&output.stdout)
            .lines()
            .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
            .filter(|m| m["reason"] == "compiler-artifact" && m["target"]["name"] == bin)
            .find_map(|m| m["executable"].as_str().map(PathBuf::from))
            .expect("cargo reported the executable");
        let copy = shared.join(bin);
        let source = std::fs::metadata(&built).expect("the built binary");
        let modified = source.modified().expect("its modification time");
        let current = std::fs::metadata(&copy).is_ok_and(|meta| {
            meta.len() == source.len() && meta.modified().is_ok_and(|time| time == modified)
        });
        if !current {
            let next = shared.join(format!("{bin}.{}", std::process::id()));
            std::fs::copy(&built, &next).expect("the copy of the binary");
            std::fs::File::options()
                .write(true)
                .open(&next)
                .and_then(|file| file.set_modified(modified))
                .expect("the copy's modification time");
            std::fs::rename(&next, &copy).expect("the copy in place");
        }
        copy
    })
}

fn stub_bin() -> &'static Path {
    static BIN: OnceLock<PathBuf> = OnceLock::new();
    binary(
        "gremlet-harness",
        "gremlet-stub-harness",
        "GREMLET_STUB_HARNESS_BIN",
        &BIN,
    )
}

fn gremlet_bin() -> &'static Path {
    static BIN: OnceLock<PathBuf> = OnceLock::new();
    binary("gremlet-cli", "gremlet", "GREMLET_BIN", &BIN)
}

/// Run `script` with `sh` in a container of workspace `key` and return its output.
async fn sh(runtime: &ContainerRuntime, key: &str, script: &str, env: &[(&str, &str)]) -> String {
    let handle = runtime
        .ensure(&WorkspaceSpec {
            key: key.to_owned(),
        })
        .await
        .unwrap();
    let mut child = runtime
        .spawn(
            &handle,
            ProcessSpec {
                program: PathBuf::from("/bin/sh"),
                args: vec!["-c".to_owned(), script.to_owned()],
                env: env
                    .iter()
                    .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                    .collect(),
                cwd: None,
            },
        )
        .await
        .unwrap();
    let mut stdout = child.take_stdout().unwrap();
    let mut stderr = child.take_stderr().unwrap();
    let mut out = String::new();
    let mut err = String::new();
    stdout.read_to_string(&mut out).await.unwrap();
    stderr.read_to_string(&mut err).await.unwrap();
    let status = child.wait().await.unwrap();
    assert_eq!(status.code, Some(0), "{script}: {out}{err}");
    out
}

/// US-06.3: a workspace container has the workspace at `/workspace` and its own home, and no
/// directory of the host's home (only the programs it runs, read-only), no Docker socket, and no
/// other workspace; it runs as the worker's user with no capabilities, under the CPU, memory, and
/// process limits of the configuration.
#[tokio::test]
async fn us_06_3_a_workspace_container_sees_only_its_workspace_under_its_limits() {
    if !docker("us_06_3_a_workspace_container_sees_only_its_workspace_under_its_limits").await {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("worker");
    std::fs::create_dir_all(&root).unwrap();
    let runtime = ContainerRuntime::new(
        &root,
        gremlet_bin(),
        ContainerConfig {
            limits: ContainerLimits {
                cpus: Some(1.5),
                memory_bytes: Some(256 * 1024 * 1024),
                pids: Some(128),
            },
            ..ContainerConfig::default()
        },
    );
    sh(
        &runtime,
        "other",
        "echo theirs > /workspace/secret.txt",
        &[],
    )
    .await;
    let other = runtime
        .paths(&WorkspaceHandle {
            key: "other".into(),
        })
        .outside;
    assert!(
        other.join("secret.txt").exists(),
        "a workspace is the host directory"
    );
    let host_home = std::env::var("HOME").unwrap();
    let out = sh(
        &runtime,
        "mine",
        r#"echo "home=$HOME pwd=$(pwd) uid=$(id -u)"
for path in "$OTHER" /var/run/docker.sock /run/docker.sock; do
  if [ -e "$path" ]; then echo "visible $path"; fi
done
awk -v home="$HOST_HOME" 'index($5, home) == 1 || index(home, $5 "/") == 1 && $5 != "/" { print $5 }' /proc/self/mountinfo |
  while read -r mount; do if [ -d "$mount" ]; then echo "visible $mount"; fi; done
echo "caps=$(grep CapEff /proc/self/status | tr -s '\t ' ' ')"
echo "cpu=$(cat /sys/fs/cgroup/cpu.max)"
echo "memory=$(cat /sys/fs/cgroup/memory.max)"
echo "pids=$(cat /sys/fs/cgroup/pids.max)""#,
        &[
            ("HOST_HOME", &host_home),
            ("OTHER", &other.display().to_string()),
        ],
    )
    .await;
    #[cfg(unix)]
    let uid = {
        use std::os::unix::fs::MetadataExt as _;
        std::fs::metadata(&root).unwrap().uid()
    };
    assert!(
        out.contains(&format!("home={HOME_PATH} pwd={WORKSPACE_PATH} uid={uid}")),
        "{out}"
    );
    assert!(!out.contains("visible"), "{out}");
    assert!(out.contains("caps=CapEff: 0000000000000000"), "{out}");
    assert!(out.contains("cpu=150000 100000"), "{out}");
    assert!(
        out.contains(&format!("memory={}", 256 * 1024 * 1024)),
        "{out}"
    );
    assert!(out.contains("pids=128"), "{out}");
}

/// Section 7.3 and ADR-0039: what a process installs in user space stays in the workspace's own
/// home for the issue's later processes, and a change outside it does not.
#[tokio::test]
async fn user_space_installs_stay_with_the_workspace_and_system_changes_do_not() {
    if !docker("user_space_installs_stay_with_the_workspace_and_system_changes_do_not").await {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let runtime = ContainerRuntime::new(dir.path(), gremlet_bin(), ContainerConfig::default());
    sh(
        &runtime,
        "ws",
        r#"mkdir -p ~/.local/bin && printf '#!/bin/sh\necho tool-ok\n' > ~/.local/bin/mytool && chmod +x ~/.local/bin/mytool
mkdir -p /tmp/system && echo gone > /tmp/system/file"#,
        &[],
    )
    .await;
    let out = sh(
        &runtime,
        "ws",
        "mytool; test -e /tmp/system/file && echo kept || echo fresh",
        &[],
    )
    .await;
    assert_eq!(out, "tool-ok\nfresh\n");
}

const SCRIPT: &str = r#"{
  "lead": [
    {"when": "keep going", "steps": [
      {"do": "tool", "name": "shell", "input": {"command": "test -d \"$STUB_CONFIG_DIR\" && echo harness-has-account; mkdir -p ~/.local/bin && printf '#!/bin/sh\\necho tool-ok\\n' > ~/.local/bin/mytool && chmod +x ~/.local/bin/mytool"}},
      {"do": "tool", "name": "command_start_background", "server": "gremlet", "input": {"command": "sleep 2; test -e ACCOUNT && echo leaked || echo no-account; mytool; echo survived", "name": "server"}},
      {"do": "tool", "name": "shell", "input": {"command": "sleep 30"}}
    ]}
  ],
  "subagents": []
}"#;

fn assign(prompt: &str) -> v1::Assign {
    v1::Assign {
        run_id: "run-1".into(),
        attempt: 1,
        issue_id: "issue-1".into(),
        adapter_contract: "1".into(),
        team: Some(v1::TeamSnapshot {
            team_id: "team".into(),
            harness: "stub".into(),
            lead: Some(v1::AgentSpec {
                handle: "lead".into(),
                model: "stub-lead".into(),
                ..Default::default()
            }),
            ..Default::default()
        }),
        workspace: Some(v1::WorkspaceSpec {
            workspace_id: "ws-1".into(),
            runtime: "host_dir".into(),
            ..Default::default()
        }),
        session: Some(v1::SessionRef {
            session_id: "session-1".into(),
            ..Default::default()
        }),
        accounts: vec![v1::AccountChoice {
            account_id: "acct".into(),
            harness: "stub".into(),
            ..Default::default()
        }],
        input: Some(v1::RunInput {
            items: vec![v1::InputItem {
                source: "trigger".into(),
                text: prompt.into(),
                ..Default::default()
            }],
        }),
        toolset: Some(v1::ToolsetManifest {
            version: "1".into(),
            tools: Vec::new(),
            definitions: Vec::new(),
        }),
        ..Default::default()
    }
}

/// Frames from the supervisor until `pick` chooses one, acknowledging events as they come.
async fn until<T>(
    supervisor: &Supervisor,
    rx: &mut mpsc::Receiver<worker_frame::Frame>,
    mut pick: impl FnMut(&worker_frame::Frame) -> Option<T>,
) -> T {
    let deadline = Instant::now() + WAIT;
    let mut seen = Vec::new();
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        let Ok(Some(frame)) = tokio::time::timeout(left, rx.recv()).await else {
            panic!("the expected frame did not come; frames so far: {seen:#?}");
        };
        seen.push(format!("{frame:?}"));
        if let worker_frame::Frame::EventBatch(batch) = &frame {
            let acked_seq = batch.events.last().map_or(0, |e| e.seq);
            let ack = v1::Ack {
                runs: vec![v1::RunAck {
                    run_id: batch.run_id.clone(),
                    attempt: batch.attempt,
                    acked_seq,
                    manifest_version: 0,
                }],
                signal_ids: Vec::new(),
            };
            supervisor.handle("", platform_frame::Frame::Ack(ack)).await;
        }
        if let Some(found) = pick(&frame) {
            return found;
        }
    }
}

/// ADR-0039 condition (a), with RUN-9 and US-15.5: in containers, a background command started by
/// the harness runs in a container of its own over the same workspace, keeps running after the
/// harness is killed, never has the login the harness had, and sees what the harness installed in
/// the workspace's home.
#[tokio::test]
async fn a_background_command_outlives_the_harness_in_its_own_container_without_the_account() {
    if !docker("a_background_command_outlives_the_harness_in_its_own_container_without_the_account")
        .await
    {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("worker");
    let account = root.join("homes").join("stub");
    std::fs::create_dir_all(&account).unwrap();
    let script = dir.path().join("script.json");
    std::fs::write(
        &script,
        SCRIPT.replace("ACCOUNT", &account.display().to_string()),
    )
    .unwrap();
    let mut login = tokio::process::Command::new(stub_bin())
        .args(["login", "--provider", "stub"])
        .env_clear()
        .env("STUB_CONFIG_DIR", &account)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    login
        .stdin
        .take()
        .unwrap()
        .write_all(b"STUB-CODE\n")
        .await
        .unwrap();
    assert!(login.wait().await.unwrap().success());
    let config = SupervisorConfig::container(&root, gremlet_bin(), ContainerConfig::default())
        .with_adapter("stub", Arc::new(StubAdapter::new(stub_bin(), &script)));
    let supervisor = Supervisor::new(config).unwrap();
    assert!(supervisor.runs_in_containers());
    let mut rx = supervisor.connected(&v1::Welcome {
        connection_id: "test".into(),
        shared: true,
        ..Default::default()
    });
    supervisor
        .handle("cmd-1", platform_frame::Frame::Assign(assign("keep going")))
        .await;
    let first_shell = until(&supervisor, &mut rx, |f| match f {
        worker_frame::Frame::EventBatch(batch) => batch.events.iter().find_map(|e| {
            let payload: Value = serde_json::from_slice(&e.payload_json).ok()?;
            (e.kind == "tool.result" && payload["output"].as_str()?.contains("account"))
                .then(|| payload["output"].as_str().unwrap().to_owned())
        }),
        _ => None,
    })
    .await;
    assert!(first_shell.contains("harness-has-account"), "{first_shell}");
    until(&supervisor, &mut rx, |f| match f {
        worker_frame::Frame::EventBatch(batch) => batch.events.iter().find_map(|e| {
            let payload: Value = serde_json::from_slice(&e.payload_json).ok()?;
            (e.kind == "tool.call" && payload["input"]["command"] == "sleep 30").then_some(())
        }),
        _ => None,
    })
    .await;
    let cancel = v1::Cancel {
        run_id: "run-1".into(),
        attempt: 1,
        reason: v1::CancelReason::Stopped.into(),
        grace: Some(prost_types::Duration {
            seconds: 0,
            nanos: 0,
        }),
    };
    supervisor
        .handle("cmd-2", platform_frame::Frame::Cancel(cancel))
        .await;
    let end = until(&supervisor, &mut rx, |f| match f {
        worker_frame::Frame::RunStatus(s) if s.phase() == v1::RunPhase::Ended => s.end.clone(),
        _ => None,
    })
    .await;
    assert_eq!(end.error_code, "process_exited", "{end:?}");
    let signal = until(&supervisor, &mut rx, |f| match f {
        worker_frame::Frame::Signal(s) => Some(s.clone()),
        _ => None,
    })
    .await;
    let body: Value = serde_json::from_slice(&signal.payload_json).unwrap();
    assert_eq!(body["status"], "exited", "{body}");
    let tail = body["output_tail"].as_str().unwrap();
    assert_eq!(
        tail.lines().collect::<Vec<_>>(),
        ["no-account", "tool-ok", "survived"],
        "{tail}"
    );
}

/// TMW-100 (D70, section 7.3): a harness run in a container on the organization's key sees its
/// login home but cannot read the worker's login in it: the login file is covered.
#[tokio::test]
async fn a_run_on_the_organizations_key_cannot_read_the_workers_login() {
    if !docker("a_run_on_the_organizations_key_cannot_read_the_workers_login").await {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("worker");
    let home = root.join("homes").join("stub");
    std::fs::create_dir_all(&home).unwrap();
    let mut login = tokio::process::Command::new(stub_bin())
        .args(["login", "--provider", "stub"])
        .env_clear()
        .env("STUB_CONFIG_DIR", &home)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    login
        .stdin
        .take()
        .unwrap()
        .write_all(b"STUB-CODE\n")
        .await
        .unwrap();
    assert!(login.wait().await.unwrap().success());
    assert!(std::fs::metadata(home.join("login.json")).unwrap().len() > 0);
    let script = dir.path().join("script.json");
    std::fs::write(
        &script,
        r#"{"lead": [{"when": "read the login", "steps": [
            {"do": "tool", "name": "shell", "input": {"command": "test -d \"$STUB_CONFIG_DIR\" && echo home-mounted; test -s \"$STUB_CONFIG_DIR/login.json\" && echo login-readable || echo login-covered"}}
        ]}], "subagents": []}"#,
    )
    .unwrap();
    let config = SupervisorConfig::container(&root, gremlet_bin(), ContainerConfig::default())
        .with_adapter("stub", Arc::new(StubAdapter::new(stub_bin(), &script)));
    let supervisor = Supervisor::new(config).unwrap();
    let mut rx = supervisor.connected(&v1::Welcome {
        connection_id: "test".into(),
        shared: true,
        ..Default::default()
    });
    let mut on_key = assign("read the login");
    on_key.accounts = vec![v1::AccountChoice {
        account_id: "organization-key".into(),
        harness: "stub".into(),
        kind: "api_key".into(),
        provider: "stub".into(),
        api_key: "stub-organization-key".into(),
    }];
    supervisor
        .handle("cmd-1", platform_frame::Frame::Assign(on_key))
        .await;
    let output = until(&supervisor, &mut rx, |f| match f {
        worker_frame::Frame::EventBatch(batch) => batch.events.iter().find_map(|e| {
            let payload: Value = serde_json::from_slice(&e.payload_json).ok()?;
            let output = payload["output"].as_str()?;
            (e.kind == "tool.result" && output.contains("login-")).then(|| output.to_owned())
        }),
        _ => None,
    })
    .await;
    assert!(output.contains("home-mounted"), "{output}");
    assert!(output.contains("login-covered"), "{output}");
    assert!(std::fs::metadata(home.join("login.json")).unwrap().len() > 0);
}

/// TMW-103: a login home that the container user's home holds several levels deep (a worker root
/// under the worker user's home) leaves no root-owned mount point behind: a later process without
/// the login can write where it was mounted, and the workspace can be destroyed.
#[tokio::test]
async fn a_workspace_is_destroyed_after_a_container_run_with_a_nested_login_home() {
    if !docker("a_workspace_is_destroyed_after_a_container_run_with_a_nested_login_home").await {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("worker");
    let host_home = PathBuf::from(std::env::var_os("HOME").unwrap());
    let nested = host_home.join(format!(".gremlet-test-{}", uuid::Uuid::now_v7().simple()));
    let login = nested.join("homes").join("stub");
    std::fs::create_dir_all(&login).unwrap();
    let runtime = Arc::new(ContainerRuntime::new(
        &root,
        gremlet_bin(),
        ContainerConfig::default(),
    ));
    let handle = runtime
        .ensure(&WorkspaceSpec { key: "ws".into() })
        .await
        .unwrap();
    let harness = runtime
        .clone()
        .for_attempt(
            &AccountHome {
                label: "stub".into(),
                dir: login.clone(),
                credential: Credential::Subscription {
                    provider: "stub".into(),
                },
            },
            &[],
        )
        .unwrap();
    let inside = Path::new(HOME_PATH).join(login.strip_prefix(&host_home).unwrap());
    let run = |runtime: Arc<dyn WorkspaceRuntime>, command: String| {
        let handle = handle.clone();
        async move {
            let mut child = runtime
                .spawn(
                    &handle,
                    ProcessSpec {
                        program: PathBuf::from("/bin/sh"),
                        args: vec!["-c".into(), command],
                        env: BTreeMap::new(),
                        cwd: None,
                    },
                )
                .await
                .unwrap();
            child.wait().await.unwrap()
        }
    };
    let status = run(harness, format!("test -d '{}'", inside.display())).await;
    assert_eq!(status.code, Some(0), "the login home is mounted");
    let plain: Arc<dyn WorkspaceRuntime> = runtime.clone();
    let status = run(plain, format!("touch '{}/after'", inside.display())).await;
    assert_eq!(
        status.code,
        Some(0),
        "the mount point belongs to the worker's user"
    );
    let result = runtime.destroy(&handle).await;
    std::fs::remove_dir_all(&nested).unwrap();
    result.unwrap();
    assert!(!root.join("meta/ws/home").exists());
}

/// A stand-in for the docker command: it records its arguments and answers the probes as a
/// daemon would, as one whose daemon is down, or as one without the image.
fn fake_docker(dir: &Path, daemon: &str) -> (PathBuf, PathBuf) {
    let program = dir.join("docker");
    let log = dir.join("docker.log");
    let version = match daemon {
        "down" => {
            r#"echo '{"Client":{"Version":"28.0.0"},"Server":null}'; echo 'Cannot connect to the Docker daemon at unix:///var/run/docker.sock. Is the docker daemon running?' >&2; exit 1"#
        }
        _ => r#"echo '{"Client":{"Version":"28.0.0"},"Server":{"Version":"28.0.0"}}'"#,
    };
    let image = if daemon == "no-image" {
        "echo '[]'; exit 1"
    } else {
        "echo '[{}]'"
    };
    std::fs::write(
        &program,
        format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\ncase \"$1 $2\" in\n  'version --format') {version} ;;\n  'image inspect') {image} ;;\n  'network inspect') echo '[{{}}]' ;;\n  *) exit 0 ;;\nesac\n",
            log.display()
        ),
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    (program, log)
}

/// ADR-0039 condition (d): a missing docker command, a daemon that does not answer, and a missing
/// image are three named errors, read from exit codes and `--format json` output only.
#[tokio::test]
async fn docker_missing_daemon_down_and_image_missing_are_told_apart() {
    let dir = tempfile::tempdir().unwrap();
    let missing = ContainerConfig {
        docker: dir.path().join("no-such-docker"),
        ..ContainerConfig::default()
    };
    let error = probe_docker(&missing).await.unwrap_err();
    assert!(matches!(error, DockerError::Missing { .. }), "{error}");
    assert_eq!(error.name(), "docker_missing");

    for (daemon, name) in [
        ("down", "docker_daemon_down"),
        ("no-image", "docker_image_missing"),
    ] {
        let sub = dir.path().join(daemon);
        std::fs::create_dir_all(&sub).unwrap();
        let (docker, _) = fake_docker(&sub, daemon);
        let config = ContainerConfig {
            docker,
            ..ContainerConfig::default()
        };
        let error = probe_docker(&config).await.unwrap_err();
        assert_eq!(error.name(), name, "{error}");
    }
    let (docker, log) = fake_docker(dir.path(), "up");
    probe_docker(&ContainerConfig {
        docker,
        ..ContainerConfig::default()
    })
    .await
    .unwrap();
    let calls = std::fs::read_to_string(log).unwrap();
    assert!(
        calls.lines().all(|line| line.contains("--format json")),
        "every probe reads a machine format: {calls}"
    );
}

/// Section 3.8: a Codex launch gets user namespaces for its own sandbox (Docker's seccomp profile
/// and masked paths relaxed) with `namespaces`, and nothing relaxed with `container`; any other
/// process never does. Every container drops all capabilities, cannot gain privileges, mounts no
/// Docker socket, and keeps secret values off the command line.
#[tokio::test]
async fn the_codex_sandbox_setting_and_the_hardening_reach_the_docker_command() {
    let dir = tempfile::tempdir().unwrap();
    let (docker, log) = fake_docker(dir.path(), "up");
    let root = dir.path().join("worker");
    std::fs::create_dir_all(&root).unwrap();
    let launch = |runtime: ContainerRuntime, env: BTreeMap<String, String>| async move {
        let handle = runtime
            .ensure(&WorkspaceSpec { key: "ws".into() })
            .await
            .unwrap();
        let mut child = runtime
            .spawn(
                &handle,
                ProcessSpec {
                    program: PathBuf::from("/usr/bin/codex"),
                    args: vec!["app-server".into(), "/var/run/docker.sock".into()],
                    env,
                    cwd: None,
                },
            )
            .await
            .unwrap();
        child.wait().await.unwrap();
    };
    let runs = |log: &Path| -> Vec<String> {
        std::fs::read_to_string(log)
            .unwrap()
            .lines()
            .filter(|line| line.starts_with("run "))
            .map(str::to_owned)
            .collect()
    };
    let codex_env = BTreeMap::from([
        (
            "CODEX_HOME".to_owned(),
            root.join("homes/codex").display().to_string(),
        ),
        ("OPENAI_API_KEY".to_owned(), "sk-test-not-a-key".to_owned()),
    ]);
    for (sandbox, relaxed) in [
        (CodexSandbox::Namespaces, true),
        (CodexSandbox::Container, false),
    ] {
        std::fs::remove_file(&log).ok();
        let config = ContainerConfig {
            docker: docker.clone(),
            codex_sandbox: sandbox,
            ..ContainerConfig::default()
        };
        launch(
            ContainerRuntime::new(&root, gremlet_bin(), config.clone()),
            codex_env.clone(),
        )
        .await;
        launch(
            ContainerRuntime::new(&root, gremlet_bin(), config),
            BTreeMap::new(),
        )
        .await;
        let runs = runs(&log);
        assert_eq!(runs.len(), 2, "{runs:?}");
        assert_eq!(
            runs[0].contains("seccomp=unconfined"),
            relaxed,
            "{sandbox:?}: {}",
            runs[0]
        );
        assert_eq!(
            runs[0].contains("systempaths=unconfined"),
            relaxed,
            "{}",
            runs[0]
        );
        assert!(!runs[1].contains("unconfined"), "{}", runs[1]);
        for run in &runs {
            assert!(run.contains("--cap-drop ALL"), "{run}");
            assert!(run.contains("no-new-privileges=true"), "{run}");
            assert!(run.contains("--pids-limit 1024"), "{run}");
            assert!(run.contains("--network gremlet-workspaces"), "{run}");
            assert!(!run.contains("source=/var/run/docker.sock"), "{run}");
            assert!(!run.contains("sk-test-not-a-key"), "{run}");
        }
    }
}

/// D70 and ADR-0039: the harness launch of an attempt mounts the login home the worker resolved,
/// and when the run uses the worker's login the target of each of its links at the target's own
/// path, so that the link resolves in the container. On the organization's key the links resolve
/// to nothing and the login files are covered (TMW-100). A process started without it, as a
/// background command is, mounts none of it.
#[tokio::test]
async fn only_the_harness_launch_mounts_the_login_and_its_links_resolve_in_the_container() {
    let dir = tempfile::tempdir().unwrap();
    let (docker, log) = fake_docker(dir.path(), "up");
    let root = dir.path().join("worker");
    let standard = dir.path().join("standard");
    std::fs::create_dir_all(&standard).unwrap();
    std::fs::write(standard.join("auth.json"), "{}").unwrap();
    let login = root.join("homes").join("codex");
    std::fs::create_dir_all(&login).unwrap();
    for name in ["auth.json", "auth.lock"] {
        std::os::unix::fs::symlink(standard.join(name), login.join(name)).unwrap();
    }
    std::fs::write(login.join("login.json"), "{}").unwrap();
    let login_files = ["login.json"];
    let runtime = Arc::new(ContainerRuntime::new(
        &root,
        gremlet_bin(),
        ContainerConfig {
            docker,
            ..ContainerConfig::default()
        },
    ));
    let handle = runtime
        .ensure(&WorkspaceSpec { key: "ws".into() })
        .await
        .unwrap();
    let home = |credential| AccountHome {
        label: "codex".into(),
        dir: login.clone(),
        credential,
    };
    let subscription = runtime
        .clone()
        .for_attempt(
            &home(Credential::Subscription {
                provider: "openai".into(),
            }),
            &login_files,
        )
        .unwrap();
    let key = runtime
        .clone()
        .for_attempt(
            &home(Credential::ApiKey {
                provider: "openai".into(),
                key: Secret::new("sk-test-not-a-key"),
            }),
            &login_files,
        )
        .unwrap();
    let plain: Arc<dyn WorkspaceRuntime> = runtime;
    for runtime in [subscription, key, plain] {
        let mut child = runtime
            .spawn(
                &handle,
                ProcessSpec {
                    program: PathBuf::from("/usr/bin/codex"),
                    args: vec![login.join("sessions").display().to_string()],
                    env: BTreeMap::from([("CODEX_HOME".to_owned(), login.display().to_string())]),
                    cwd: None,
                },
            )
            .await
            .unwrap();
        child.wait().await.unwrap();
    }
    let runs: Vec<String> = std::fs::read_to_string(log)
        .unwrap()
        .lines()
        .filter(|line| line.starts_with("run "))
        .map(str::to_owned)
        .collect();
    assert_eq!(runs.len(), 3, "{runs:?}");
    let bind = |path: &Path| format!("\"source={0}\",\"target={0}\"", path.display());
    assert!(runs[0].contains(&bind(&login)), "{}", runs[0]);
    assert!(
        runs[0].contains(&bind(&standard.join("auth.json"))),
        "{}",
        runs[0]
    );
    assert!(
        !runs[0].contains("auth.lock"),
        "a link to nothing mounts nothing: {}",
        runs[0]
    );
    assert!(runs[1].contains(&bind(&login)), "{}", runs[1]);
    assert!(
        !runs[1].contains("auth.json"),
        "on the organization's key the login itself stays out: {}",
        runs[1]
    );
    let covered = format!(
        "\"source=/dev/null\",\"target={}\",readonly",
        login.join("login.json").display()
    );
    assert!(
        runs[1].contains(&covered),
        "on the organization's key a login file is covered: {}",
        runs[1]
    );
    assert!(!runs[0].contains("/dev/null"), "{}", runs[0]);
    assert!(!runs[2].contains(&bind(&login)), "{}", runs[2]);
    assert!(!runs[2].contains("auth.json"), "{}", runs[2]);
}

/// Section 7.3: Docker keeps a workspace container off the internal network of the bundled
/// Compose install. A listener on an `internal: true` network, as Postgres is, cannot be reached
/// from the workspace network by its address.
#[tokio::test]
async fn a_workspace_container_cannot_reach_the_compose_internal_network() {
    if !docker("a_workspace_container_cannot_reach_the_compose_internal_network").await {
        return;
    }
    let docker = |args: &[&str]| {
        let output = std::process::Command::new("docker")
            .args(args)
            .output()
            .unwrap();
        (
            output.status.success(),
            String::from_utf8_lossy(&output.stdout).trim().to_owned(),
        )
    };
    let suffix = uuid::Uuid::now_v7().simple().to_string();
    let network = format!("gremlet-test-internal-{suffix}");
    let listener = format!("gremlet-test-postgres-{suffix}");
    assert!(docker(&["network", "create", "--internal", &network]).0);
    let (started, _) = docker(&[
        "run",
        "--detach",
        "--rm",
        "--name",
        &listener,
        "--network",
        &network,
        gremlet_worker::IMAGE,
        "sh",
        "-c",
        "while true; do nc -l -p 5432 < /dev/null; done",
    ]);
    let (_, address) = docker(&[
        "inspect",
        "--format",
        "{{json .NetworkSettings.Networks}}",
        &listener,
    ]);
    let address: Value = serde_json::from_str(&address).unwrap_or(Value::Null);
    let ip = address[&network]["IPAddress"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let (peer_ok, peer) = docker(&[
        "run",
        "--rm",
        "--network",
        &network,
        gremlet_worker::IMAGE,
        "sh",
        "-c",
        &format!("nc -z -w 2 {ip} 5432 && echo open || echo closed"),
    ]);
    let reached = gremlet_worker::reachable_from_workspace(
        &ContainerConfig::default(),
        &[format!("{ip}:5432").parse().unwrap()],
    )
    .await;
    docker(&["rm", "--force", &listener]);
    docker(&["network", "rm", &network]);
    assert!(started, "the listener started");
    assert!(
        peer_ok && peer == "open",
        "a peer on the internal network reaches it: {peer}"
    );
    assert_eq!(reached.unwrap(), Vec::<std::net::SocketAddr>::new());
}

/// Sections 7.2 and 7.3: the doctor says before any run that a worker the platform called shared
/// cannot run attempts on the host, and names why containers cannot start.
#[tokio::test]
async fn the_doctor_fails_a_shared_worker_on_the_host_and_names_docker_problems() {
    let dir = tempfile::tempdir().unwrap();
    let state = gremlet_worker::StateDir::new(dir.path().join("state"));
    std::fs::create_dir_all(state.path()).unwrap();
    let checks = gremlet_worker::doctor_runtime(&state, None).await;
    assert_eq!(checks.len(), 1);
    assert_eq!(
        checks[0].outcome,
        gremlet_worker::Outcome::Pass,
        "{checks:?}"
    );
    std::fs::write(state.path().join("shared"), b"").unwrap();
    let checks = gremlet_worker::doctor_runtime(&state, None).await;
    assert_eq!(
        checks[0].outcome,
        gremlet_worker::Outcome::Fail,
        "{checks:?}"
    );
    assert!(
        checks[0].detail.contains("host_runtime_shared"),
        "{checks:?}"
    );
    assert!(
        checks[0]
            .fix
            .as_deref()
            .unwrap()
            .contains("--runtime container")
    );
    if !cfg!(target_os = "linux") {
        return;
    }
    let (docker, _) = fake_docker(dir.path(), "no-image");
    let config = ContainerConfig {
        docker,
        ..ContainerConfig::default()
    };
    let checks = gremlet_worker::doctor_runtime(&state, Some(&config)).await;
    assert_eq!(
        checks[0].outcome,
        gremlet_worker::Outcome::Fail,
        "{checks:?}"
    );
    assert!(
        checks[0].detail.starts_with("docker_image_missing"),
        "{checks:?}"
    );
    assert_eq!(
        checks[1].outcome,
        gremlet_worker::Outcome::Skip,
        "{checks:?}"
    );
}
