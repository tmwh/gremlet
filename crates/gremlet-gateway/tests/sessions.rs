//! Sessions and workspace checkpoints through the gateway (architecture sections 4.5 and 6.2 to
//! 6.5, WP-13): two workers with the stub harness, the real session endpoints, the orchestrator
//! placing the runs, and the platform's store. Test names carry the story and acceptance test of
//! docs/m1-specification.md section 4 whose storage part they prove; the end-to-end tests of
//! US-22 also need the run frames (WP-07) and placement (WP-06).

#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use async_trait::async_trait;
use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use ed25519_dalek::{Signer as _, SigningKey};
use gremlet_core::blob::{BlobHash, MAX_WORKER_BLOB_BYTES};
use gremlet_core::id::{CheckpointId, IssueId, RunId, TeamId, WorkerId};
use gremlet_core::model::{Harness, Via, WorkerAvailability};
use gremlet_core::worker::{Capabilities, Connection, HarnessInstallation, WorkerCredential};
use gremlet_harness::host::HostRuntime;
use gremlet_harness::stub::StubAdapter;
use gremlet_harness::{
    AccountHome, AccountStatus, Bundle, Credential, EmittedIndex, Event, HarnessAdapter,
    HarnessDescriptor, HarnessSession, ImportReport, Input, Installation, LoginMethod, ProcessSpec,
    RunCx, SessionCx, SessionLayout, WorkspaceHandle, WorkspaceRuntime,
};
use gremlet_ops::runs::{
    AssignCommand, BatchOutcome, Command, EndReport, IncomingEvent, ReportedPhase, StatusReport,
};
use gremlet_ops::scheduler::Scheduler;
use gremlet_ops::testing::{TestOrganization, TestPlatform};
use gremlet_ops::{
    Placement, PlacementRequest, Platform, Registry, Retention, RunReport, SessionService,
    WorkerChooser,
};
use gremlet_proto::v1::{
    self, CheckpointReady, CheckpointReceipt, EnrollRequest, SessionDivergence, SessionManifest,
    TokenRequest, platform_frame, worker_frame,
};
use gremlet_proto::{auth_message, paths};
use gremlet_worker::sync::{self, Target};
use gremlet_worker::{
    Api, ApiError, ApiRemote, CopyAnswer, SessionRemote, Supervisor, SupervisorConfig, SyncError,
};
use prost::Message as _;
use serde_json::{Value, json};
use tokio::io::AsyncWriteExt as _;
use tokio::sync::mpsc;
use tower::ServiceExt as _;

const WAIT: Duration = Duration::from_secs(30);
const CANARY: &str = "kestrel-41";

const SCRIPT: &str = r#"{
  "lead": [
    {"when": "lost-1", "steps": [
      {"do": "tool", "name": "write", "input": {"path": "apps/web/feature.txt", "text": "from run one\n"}},
      {"do": "tool", "name": "write", "input": {"path": "../notes.md", "text": "the workspace's own notes\n"}},
      {"do": "say", "text": "wrote"}
    ]},
    {"when": "lost-2", "steps": [
      {"do": "tool", "name": "write", "input": {"path": "apps/web/more.txt", "text": "from run two\n"}},
      {"do": "say", "text": "wrote more"}
    ]},
    {"when": "changes-1", "steps": [
      {"do": "tool", "name": "shell", "input": {"command": "printf 'two\\n' >> apps/web/index.ts && git add apps/web/index.ts && git -c user.name=Lead -c user.email=lead@example.invalid commit --quiet -m 'Extend the index' && git push --quiet origin HEAD && printf '# Plan\\n' > PLAN.md && printf 'draft\\n' >> docs/guide.md"}},
      {"do": "say", "text": "changed"}
    ]},
    {"when": "drive-1", "steps": [
      {"do": "tool", "name": "shell", "input": {"command": "cat drive/organization/handbook.md drive/team/plan.md && test ! -e drive/member && printf 'The run.' > drive/team/plan.md && mkdir -p drive/team/notes && printf 'New notes.' > drive/team/notes/new.md && printf 'x' > drive/organization/sneaky.md && mkdir -p drive/team/rules && printf 'r' > drive/team/rules/deploy.md && rm drive/project/old.md"}},
      {"do": "say", "text": "{{instructions}}"}
    ]},
    {"when": "drive-3", "steps": [
      {"do": "tool", "name": "shell", "input": {"command": "for i in $(seq -w 14); do { printf '%s' $i; head -c 7999998 /dev/zero; } > drive/team/big$i.bin; done"}},
      {"do": "say", "text": "wrote fourteen files"}
    ]},
    {"when": "drive-2", "steps": [
      {"do": "tool", "name": "shell", "input": {"command": "for i in $(seq 600); do test -e go && break; sleep 0.1; done; printf 'The run.' > drive/team/plan.md"}},
      {"do": "say", "text": "wrote the plan"}
    ]},
    {"when": "moved-", "steps": [{"do": "say", "text": "session began with: {{first_prompt}}"}]},
    {"when": "first", "steps": [{"do": "say", "text": "noted"}]},
    {"when": "second", "steps": [{"do": "say", "text": "session began with: {{first_prompt}}"}]}
  ],
  "subagents": []
}"#;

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

/// Places every run on whichever worker the test names.
struct Pick(Mutex<WorkerId>);

#[async_trait]
impl WorkerChooser for Pick {
    async fn choose(&self, _: &Platform, _: &PlacementRequest) -> gremlet_core::Result<Placement> {
        Ok(Placement::Worker(*self.0.lock().unwrap()))
    }
}

/// One enrolled worker: its key, token, a machine directory, and a supervisor that syncs
/// through the real gateway.
struct TestWorker {
    id: WorkerId,
    credential: WorkerCredential,
    token: String,
    /// The connection the worker is recorded on.
    connection: uuid::Uuid,
    _dir: tempfile::TempDir,
    root: PathBuf,
    supervisor: Supervisor,
    rx: mpsc::Receiver<worker_frame::Frame>,
    frames: Vec<worker_frame::Frame>,
    /// How long `until` waits for a frame.
    wait: Duration,
}

impl TestWorker {
    fn remote(&self, origin: &str) -> ApiRemote {
        ApiRemote::with_token(Api::new(origin).unwrap(), self.token.clone())
    }

    async fn send(&self, command_id: &str, frame: platform_frame::Frame) {
        assert!(self.supervisor.handle(command_id, frame).await);
    }

    /// Read frames, acknowledging events and ends as the gateway would, until `pick` chooses one.
    async fn until<T>(&mut self, mut pick: impl FnMut(&worker_frame::Frame) -> Option<T>) -> T {
        let deadline = Instant::now() + self.wait;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let frame = tokio::time::timeout(left, self.rx.recv())
                .await
                .expect("the expected frame within the deadline")
                .expect("the supervisor's channel is open");
            let ack = match &frame {
                worker_frame::Frame::EventBatch(batch) => Some((
                    batch.run_id.clone(),
                    batch.attempt,
                    batch.events.last().map_or(0, |e| e.seq),
                )),
                worker_frame::Frame::RunStatus(s) if s.phase() == v1::RunPhase::Ended => {
                    Some((s.run_id.clone(), s.attempt, u64::MAX))
                }
                _ => None,
            };
            if let Some((run_id, attempt, seq)) = ack {
                let seq = if seq == u64::MAX {
                    self.last_seq(&run_id)
                } else {
                    seq
                };
                let ack = v1::Ack {
                    runs: vec![v1::RunAck {
                        run_id,
                        attempt,
                        acked_seq: seq,
                        manifest_version: 0,
                    }],
                    signal_ids: Vec::new(),
                };
                self.send("", platform_frame::Frame::Ack(ack)).await;
            }
            self.frames.push(frame.clone());
            if let Some(found) = pick(&frame) {
                return found;
            }
        }
    }

    fn last_seq(&self, run_id: &str) -> u64 {
        self.frames
            .iter()
            .filter_map(|f| match f {
                worker_frame::Frame::EventBatch(b) if b.run_id == run_id => {
                    b.events.last().map(|e| e.seq)
                }
                _ => None,
            })
            .max()
            .unwrap_or(0)
    }

    async fn ended(&mut self, run_id: &str) -> v1::EndReport {
        self.until(|frame| match frame {
            worker_frame::Frame::RunStatus(s)
                if s.run_id == run_id && s.phase() == v1::RunPhase::Ended =>
            {
                s.end.clone()
            }
            _ => None,
        })
        .await
    }

    async fn acked(&mut self, command_id: &str) {
        self.until(|frame| match frame {
            worker_frame::Frame::CommandAck(a) if a.command_ids.iter().any(|c| c == command_id) => {
                Some(())
            }
            _ => None,
        })
        .await;
    }

    fn messages(&self, run_id: &str) -> Vec<String> {
        self.frames
            .iter()
            .filter_map(|f| match f {
                worker_frame::Frame::EventBatch(b) if b.run_id == run_id => Some(b.events.clone()),
                _ => None,
            })
            .flatten()
            .filter(|e| e.kind == "message")
            .filter_map(|e| {
                let payload: Value = serde_json::from_slice(&e.payload_json).ok()?;
                payload["text"].as_str().map(str::to_owned)
            })
            .collect()
    }

    fn notices(&self, run_id: &str) -> Vec<Value> {
        self.frames
            .iter()
            .filter_map(|f| match f {
                worker_frame::Frame::EventBatch(b) if b.run_id == run_id => Some(b.events.clone()),
                _ => None,
            })
            .flatten()
            .filter(|e| e.kind == "notice")
            .filter_map(|e| serde_json::from_slice(&e.payload_json).ok())
            .collect()
    }

    fn phases(&self, run_id: &str) -> Vec<v1::RunPhase> {
        self.frames
            .iter()
            .filter_map(|f| match f {
                worker_frame::Frame::RunStatus(s) if s.run_id == run_id => Some(s.phase()),
                _ => None,
            })
            .collect()
    }

    fn workspace(&self, id: &str) -> PathBuf {
        self.root.join("ws").join(id)
    }
}

struct World {
    test: TestPlatform,
    platform: Arc<Platform>,
    objects: tempfile::TempDir,
    alpha: TestOrganization,
    bravo: TestOrganization,
    origin: String,
    instance: String,
    router: Router,
    server: tokio::task::JoinHandle<()>,
    script: tempfile::TempDir,
    pick: Pick,
    assigns: Mutex<Vec<AssignCommand>>,
}

async fn world() -> Option<World> {
    let test = TestPlatform::new().await?;
    let alpha = test.organization("alpha", "ALP").await;
    let bravo = test.organization("bravo", "BRV").await;
    let objects = tempfile::tempdir().unwrap();
    let platform = Arc::new(
        Platform::new(
            test.database().clone(),
            Registry::standard(),
            gremlet_ops::Keyring::new(gremlet_ops::testing::master_key()),
        )
        .with_blob_store(gremlet_ops::BlobStore::local(objects.path()).unwrap()),
    );
    let instance = platform.instance_id().await.unwrap().to_string();
    let mut config = gremlet_gateway::GatewayConfig::new(instance.clone(), None);
    config.max_uploads = 2;
    let gateway = gremlet_gateway::Gateway::with_sessions(
        config,
        platform.worker_store(),
        platform.sessions().unwrap().clone(),
    );
    let router = gateway.with_runs(platform.clone()).router();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let served = router.clone();
    let server = tokio::spawn(async move { axum::serve(listener, served).await.unwrap() });
    let script = tempfile::tempdir().unwrap();
    std::fs::write(script.path().join("script.json"), SCRIPT).unwrap();
    Some(World {
        test,
        platform,
        objects,
        alpha,
        bravo,
        origin,
        instance,
        router,
        server,
        script,
        pick: Pick(Mutex::new(WorkerId::new())),
        assigns: Mutex::new(Vec::new()),
    })
}

impl World {
    fn sessions(&self) -> &SessionService {
        self.platform.sessions().unwrap()
    }

    async fn ok(&self, org: &TestOrganization, name: &str, input: Value) -> Value {
        self.platform
            .call(org.principal.clone(), Via::Api, name, input)
            .await
            .unwrap_or_else(|error| panic!("{name}: {error}"))
    }

    /// A project, a team, and an issue assigned to it.
    async fn issue(&self, org: &TestOrganization) -> IssueId {
        let project = self
            .ok(
                org,
                "project.create",
                json!({ "name": "Core", "key": "CORE" }),
            )
            .await;
        let team = self
            .ok(
                org,
                "team.create",
                json!({ "project_id": project["id"], "name": "Builders", "harness": "codex",
                    "lead": { "name": "Lead" } }),
            )
            .await;
        self.ok(
            org,
            "organization_key.set",
            json!({ "harness": "codex", "api_key": "sk-test-not-a-real-key" }),
        )
        .await;
        let issue = self
            .ok(
                org,
                "issue.create",
                json!({ "title": "Keep the session", "assignee_team_id": team["id"],
                    "project_id": project["id"] }),
            )
            .await;
        issue["id"].as_str().unwrap().parse().unwrap()
    }

    /// Enroll a worker of `org` and give it a supervisor that syncs through the gateway.
    async fn worker(&self, org: &TestOrganization, n: u8) -> TestWorker {
        self.worker_with(org, n, Arc::new(self.stub())).await
    }

    fn stub(&self) -> StubAdapter {
        StubAdapter::new(stub_bin(), self.script.path().join("script.json"))
    }

    /// As [`World::worker`], with `adapter` as the worker's stub harness.
    async fn worker_with(
        &self,
        org: &TestOrganization,
        n: u8,
        adapter: Arc<dyn HarnessAdapter>,
    ) -> TestWorker {
        let api = Api::new(&self.origin).unwrap();
        let key = SigningKey::from_bytes(&[n; 32]);
        let issued = self.ok(org, "enrollment_token.create", json!({})).await;
        let enrolled = api
            .enroll(&EnrollRequest {
                enrollment_token: issued["token"].as_str().unwrap().to_owned(),
                public_key: key.verifying_key().to_bytes().to_vec(),
                hostname: format!("worker-{n}"),
                os: "linux".into(),
                arch: "x86_64".into(),
                worker_version: "0.0.0".into(),
            })
            .await
            .unwrap();
        let id: WorkerId = enrolled.worker_id.parse().unwrap();
        let challenge = api.challenge(&id.to_string()).await.unwrap();
        let signature = key.sign(&auth_message(&self.instance, &challenge.nonce));
        let token = api
            .token(&TokenRequest {
                worker_id: id.to_string(),
                nonce: challenge.nonce,
                signature: signature.to_bytes().to_vec(),
            })
            .await
            .unwrap()
            .access_token;
        let credential = WorkerCredential {
            worker_id: id,
            organization_id: org.id,
            public_key: key.verifying_key().to_bytes(),
            revoked_at: None,
            shared: false,
            owner_deactivated: false,
        };
        let connection = uuid::Uuid::now_v7();
        self.platform
            .worker_store()
            .connected(
                &credential,
                Connection {
                    connection_id: connection,
                    gateway_replica: "test".into(),
                    at: SystemTime::now(),
                    worker_version: "0.0.0".into(),
                    availability: WorkerAvailability::Accepting,
                    // A shared worker is given a team's work only when it runs attempts in
                    // containers, which is what placement and a move read here.
                    features: vec![gremlet_proto::features::RUNTIME_CONTAINER.to_owned()],
                    protocol_minor: 1,
                },
            )
            .await
            .unwrap();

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
        let path = std::env::var("PATH").unwrap_or_default();
        let remote = Arc::new(ApiRemote::with_token(api, token.clone()));
        let config = SupervisorConfig::host(
            &root,
            gremlet_bin(),
            BTreeMap::from([("PATH".to_owned(), path)]),
        )
        .with_adapter("stub", adapter)
        .with_sessions(remote);
        let supervisor = Supervisor::new(config).unwrap();
        let rx = supervisor.connected(&v1::Welcome {
            connection_id: format!("worker-{n}"),
            ..Default::default()
        });
        TestWorker {
            id,
            credential,
            token,
            connection,
            _dir: dir,
            root,
            supervisor,
            rx,
            frames: Vec::new(),
            wait: WAIT,
        }
    }

    /// One orchestrator pass that places the issue's queued run on `worker` and sends its
    /// assignment, which waits in the worker's outbox; returns the run.
    async fn place(&self, org: &TestOrganization, worker: &TestWorker) -> (RunId, u32) {
        *self.pick.0.lock().unwrap() = worker.id;
        self.placed(org, worker, &self.pick).await
    }

    /// One orchestrator pass in which `chooser` places the issue's queued run, which must go to
    /// `worker`; returns the run, its assignment waiting in the worker's outbox.
    async fn placed(
        &self,
        org: &TestOrganization,
        worker: &TestWorker,
        chooser: &dyn WorkerChooser,
    ) -> (RunId, u32) {
        self.platform
            .orchestrate(org.id, chooser, self.platform.runs())
            .await
            .unwrap();
        let assign = self
            .platform
            .runs()
            .outbox(&worker.credential)
            .await
            .unwrap()
            .into_iter()
            .rev()
            .find_map(|outgoing| match outgoing.command {
                Command::Assign(assign) => Some(*assign),
                _ => None,
            })
            .expect("the run was placed");
        let mut assigns = self.assigns.lock().unwrap();
        assert!(
            !assigns.contains(&assign),
            "the run was placed on this pass"
        );
        let run = (assign.run_id.parse().unwrap(), assign.attempt);
        assigns.push(assign);
        run
    }

    /// The worker reports that it offers Codex, as a worker's inventory does: a move and the
    /// scheduler's placement read it.
    async fn offers_codex(&self, worker: &TestWorker) {
        self.platform
            .worker_store()
            .set_capabilities(
                &worker.credential,
                worker.connection,
                Capabilities {
                    harnesses: vec![HarnessInstallation {
                        harness: Harness::Codex,
                        version: "0.9.0".to_owned(),
                    }],
                    max_attempts: Some(4),
                },
                SystemTime::now(),
            )
            .await
            .unwrap();
    }

    /// The assignment the platform sent for `run`.
    fn queued(&self, run: (RunId, u32)) -> AssignCommand {
        self.assigns
            .lock()
            .unwrap()
            .iter()
            .find(|assign| assign.run_id == run.0.to_string() && assign.attempt == run.1)
            .cloned()
            .unwrap()
    }

    async fn end(&self, org: &TestOrganization, run: (RunId, u32)) {
        self.platform
            .report_run(
                org.id,
                run.0,
                run.1,
                RunReport::Ended {
                    failure: None,
                    note: None,
                },
            )
            .await
            .unwrap();
    }

    /// The platform's assignment for `run` with its stored copies, for the stub harness.
    fn assign(&self, run: (RunId, u32), prompt: &str) -> v1::Assign {
        let queued = self.queued(run);
        v1::Assign {
            run_id: run.0.to_string(),
            attempt: run.1,
            issue_id: "issue".into(),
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
                workspace_id: queued.workspace.workspace_id,
                runtime: "host_dir".into(),
                checkpoint_id: queued.workspace.checkpoint_id,
                ..Default::default()
            }),
            session: Some(v1::SessionRef {
                session_id: queued.session.session_id,
                harness_session_id: queued.session.harness_session_id,
                manifest_version: queued.session.manifest_version,
                seed: queued.session.seed,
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
            ..Default::default()
        }
    }

    /// The bytes the backend holds for an object.
    fn stored_object(&self, org: &TestOrganization, hash: BlobHash) -> PathBuf {
        self.objects
            .path()
            .join(org.id.to_string())
            .join(hash.to_string())
    }

    async fn status(&self, method: Method, path: &str, token: &str, body: Vec<u8>) -> StatusCode {
        let request = Request::builder()
            .method(method)
            .uri(path)
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::from(body))
            .unwrap();
        self.router.clone().oneshot(request).await.unwrap().status()
    }

    async fn finish(self) {
        self.server.abort();
        let _ = self.server.await;
        self.test.drop().await;
    }
}

fn chunks_of(manifest: &SessionManifest) -> Vec<BlobHash> {
    manifest
        .files
        .iter()
        .flat_map(|f| f.chunks.iter())
        .map(|c| BlobHash::from_bytes(c).unwrap())
        .collect()
}

/// US-22.2 and US-22.4, storage part: a session written on one worker is synced to the platform
/// encrypted, and another worker of the same organization, holding the next run's attempt,
/// restores the current copy through the adapter and resumes it with the harness's memory. A
/// worker without the attempt, a worker of another organization, and the first worker once its
/// attempt is over get nothing, and the first worker's late copy cannot replace the newer one.
#[tokio::test]
async fn us_22_4_a_session_moves_to_another_worker_and_resumes_there() {
    let Some(w) = world().await else {
        return;
    };
    let issue = w.issue(&w.alpha).await;
    let mut a = w.worker(&w.alpha, 1).await;
    let mut b = w.worker(&w.alpha, 2).await;
    let c = w.worker(&w.alpha, 3).await;
    let d = w.worker(&w.bravo, 4).await;
    let _ = issue;

    let first = w.place(&w.alpha, &a).await;
    let assign = w.assign(first, &format!("first: the canary is {CANARY}"));
    let session_id = assign.session.clone().unwrap().session_id;
    assert_eq!(assign.session.as_ref().unwrap().manifest_version, 0);
    a.send("assign-1", platform_frame::Frame::Assign(assign))
        .await;
    let end = a.ended(&first.0.to_string()).await;
    assert_eq!(end.reason, "completed", "run one ended cleanly: {end:?}");

    let remote_a = a.remote(&w.origin);
    let copy = remote_a
        .get_manifest(&session_id, &first.0.to_string(), first.1)
        .await
        .unwrap()
        .expect("the holder of the attempt reads the current copy");
    assert!(copy.version >= 1, "the final sync stored a version");
    let chunks = chunks_of(&copy);
    assert!(!chunks.is_empty());
    for hash in &chunks {
        let stored = std::fs::read(w.stored_object(&w.alpha, *hash)).unwrap();
        assert!(
            !stored
                .windows(CANARY.len())
                .any(|window| window == CANARY.as_bytes()),
            "the backend holds the session's chunks encrypted"
        );
    }

    for (who, worker) in [
        ("a worker without the attempt", &c),
        ("another organization's worker", &d),
    ] {
        let remote = worker.remote(&w.origin);
        assert_eq!(
            remote
                .get_manifest(&session_id, &first.0.to_string(), first.1)
                .await
                .unwrap(),
            None,
            "{who} cannot read the manifest"
        );
        for hash in &chunks {
            assert_eq!(
                remote.get_chunk(*hash, 1).await.unwrap(),
                None,
                "{who} cannot read a chunk"
            );
            assert!(
                !remote.has_chunk(*hash).await.unwrap(),
                "{who} cannot probe a chunk"
            );
        }
    }

    w.end(&w.alpha, first).await;
    assert_eq!(
        remote_a
            .get_manifest(&session_id, &first.0.to_string(), first.1)
            .await
            .unwrap(),
        None,
        "the grant ends with the attempt"
    );
    w.ok(
        &w.alpha,
        "comment.add",
        json!({ "issue": issue.to_string(), "body": "Carry on." }),
    )
    .await;
    let second = w.place(&w.alpha, &b).await;
    let assign = w.assign(second, "second");
    let reference = assign.session.clone().unwrap();
    assert_eq!(
        reference.session_id, session_id,
        "the same team keeps the same session"
    );
    assert_eq!(reference.manifest_version, copy.version);
    assert!(!reference.harness_session_id.is_empty());
    b.send("assign-2", platform_frame::Frame::Assign(assign))
        .await;
    let end = b.ended(&second.0.to_string()).await;
    assert_eq!(end.reason, "completed", "run two ended cleanly: {end:?}");
    assert!(
        b.phases(&second.0.to_string())
            .contains(&v1::RunPhase::RestoringSession)
    );
    let expected = format!("session began with: first: the canary is {CANARY}");
    assert!(
        b.messages(&second.0.to_string())
            .iter()
            .any(|m| m.contains(&expected)),
        "the resumed harness remembers the first run: {:?}",
        b.messages(&second.0.to_string())
    );

    let newer = b
        .remote(&w.origin)
        .get_manifest(&session_id, &second.0.to_string(), second.1)
        .await
        .unwrap()
        .expect("the new holder reads its copy");
    assert!(newer.version > copy.version);

    let mut late = copy.clone();
    late.version = newer.version + 1;
    assert_eq!(
        remote_a.put_manifest(&late).await.unwrap(),
        CopyAnswer::Stale,
        "a stale worker's late copy is refused"
    );
    let mut forged = newer.clone();
    forged.version = newer.version + 1;
    for (who, worker) in [
        ("a worker without the attempt", &c),
        ("another organization's worker", &d),
    ] {
        let answer = worker.remote(&w.origin).put_manifest(&forged).await;
        assert!(
            matches!(
                answer,
                Ok(CopyAnswer::Stale) | Err(ApiError::Status { status: 404, .. })
            ),
            "{who} cannot store a copy: {answer:?}"
        );
    }
    let path = format!("{}{session_id}/manifest", paths::SESSION_PREFIX);
    assert_eq!(
        w.status(Method::PUT, &path, &d.token, forged.encode_to_vec())
            .await,
        StatusCode::NOT_FOUND,
        "another organization's session does not exist for a bravo worker"
    );
    let divergence = format!("{}{session_id}/divergence", paths::SESSION_PREFIX);
    let report = SessionDivergence {
        run_id: second.0.to_string(),
        attempt: second.1,
        local_version: 1,
    };
    assert_eq!(
        w.status(Method::POST, &divergence, &d.token, report.encode_to_vec())
            .await,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        w.status(Method::POST, &divergence, &c.token, report.encode_to_vec())
            .await,
        StatusCode::NOT_FOUND
    );
    w.finish().await;
}

/// The stub, refusing the session another worker began, as a harness does that cannot resume a
/// moved session, at the point a harness can refuse one. The flag is set once the one resume it
/// is asked to start was refused: a session it began itself resumes.
struct CannotResume(StubAdapter, Refuses, AtomicBool);

/// Where a harness refuses a session it cannot resume.
#[derive(Clone, Copy)]
enum Refuses {
    /// The copy itself, when it is restored.
    TheCopy,
    /// The resume, when it is asked to start: the copy was restored, and the start fails.
    AtLaunch,
    /// The resume, once its process is up: the start succeeds, and the run's only output is
    /// its end with the refusal.
    OnceStarted,
    /// Every resume, as it is asked to start, with an error that names no refusal, as a harness
    /// does whose refusal is not known: the start fails, and fails again when asked again.
    WithAnError,
    /// Every resume, once its process is up, by exiting with an error that names no refusal,
    /// which is how oh-my-pi's early exit reads: the run's only output is its end.
    ExitingAtOnce,
}

const REFUSAL: &str = "this harness cannot resume a session begun elsewhere";
const FAILURE: &str = "the harness exited before it was ready";

/// A harness process whose one word is its end with an error: that it will not resume the
/// session, or one that names no refusal.
struct Refused {
    code: &'static str,
    message: &'static str,
    retryable: bool,
}

#[async_trait]
impl HarnessSession for Refused {
    fn events(
        &mut self,
    ) -> futures_util::stream::BoxStream<'static, gremlet_harness::AdapterOutput> {
        use futures_util::StreamExt as _;
        futures_util::stream::iter([gremlet_harness::AdapterOutput::Ended(
            gremlet_harness::EndReport {
                reason: gremlet_harness::EndReason::HarnessError {
                    code: self.code.to_owned(),
                    message: self.message.to_owned(),
                    retryable: self.retryable,
                },
                harness_session_id: String::new(),
                usage: gremlet_harness::UsageTotals::default(),
            },
        )])
        .boxed()
    }

    async fn deliver(
        &mut self,
        _: gremlet_harness::Message,
        _: gremlet_harness::DeliverMode,
    ) -> gremlet_harness::Result<gremlet_harness::Delivery> {
        Err(gremlet_harness::Error::Protocol(REFUSAL.to_owned()))
    }

    async fn interrupt(&mut self) -> gremlet_harness::Result<()> {
        Ok(())
    }

    async fn compact(&mut self) -> gremlet_harness::Result<()> {
        Ok(())
    }

    async fn answer_permission(
        &mut self,
        _: gremlet_harness::PermissionId,
        _: gremlet_harness::PermissionDecision,
    ) -> gremlet_harness::Result<()> {
        Ok(())
    }

    async fn shutdown(&mut self, _: Duration) -> gremlet_harness::Result<()> {
        Ok(())
    }
}

#[async_trait]
impl HarnessAdapter for CannotResume {
    fn descriptor(&self) -> HarnessDescriptor {
        self.0.descriptor()
    }

    async fn probe(&self, rt: &dyn WorkspaceRuntime) -> gremlet_harness::Result<Installation> {
        self.0.probe(rt).await
    }

    fn login_home(&self, worker_root: &Path) -> gremlet_harness::Result<PathBuf> {
        self.0.login_home(worker_root)
    }

    async fn account_status(&self, home: &AccountHome) -> gremlet_harness::Result<AccountStatus> {
        self.0.account_status(home).await
    }

    fn login_files(&self) -> &'static [&'static str] {
        self.0.login_files()
    }

    fn login_command(&self, home: &AccountHome, method: LoginMethod) -> ProcessSpec {
        self.0.login_command(home, method)
    }

    fn session_layout(&self, cx: &SessionCx) -> gremlet_harness::Result<SessionLayout> {
        self.0.session_layout(cx)
    }

    async fn import_session(
        &self,
        cx: &SessionCx,
        bundle: &Bundle,
    ) -> gremlet_harness::Result<ImportReport> {
        match self.1 {
            Refuses::TheCopy => Err(gremlet_harness::Error::Invalid(REFUSAL.to_owned())),
            Refuses::AtLaunch
            | Refuses::OnceStarted
            | Refuses::WithAnError
            | Refuses::ExitingAtOnce => self.0.import_session(cx, bundle).await,
        }
    }

    async fn start(
        &self,
        cx: &RunCx,
        input: Input,
    ) -> gremlet_harness::Result<Box<dyn HarnessSession>> {
        let moved = cx.session.harness_session_id.is_some() && !self.2.swap(true, Ordering::SeqCst);
        match self.1 {
            Refuses::AtLaunch if moved => {
                Err(gremlet_harness::Error::ResumeRefused(REFUSAL.to_owned()))
            }
            Refuses::OnceStarted if moved => Ok(Box::new(Refused {
                code: gremlet_harness::RESUME_REFUSED,
                message: REFUSAL,
                retryable: false,
            })),
            Refuses::ExitingAtOnce if cx.session.harness_session_id.is_some() => {
                Ok(Box::new(Refused {
                    code: "process_exited",
                    message: FAILURE,
                    retryable: true,
                }))
            }
            Refuses::WithAnError if cx.session.harness_session_id.is_some() => {
                Err(gremlet_harness::Error::Protocol(FAILURE.to_owned()))
            }
            _ => self.0.start(cx, input).await,
        }
    }

    async fn backfill(
        &self,
        cx: &SessionCx,
        emitted: &EmittedIndex,
    ) -> gremlet_harness::Result<Vec<Event>> {
        self.0.backfill(cx, emitted).await
    }
}

/// The fallback of WRK-12 and AGT-8 (D32, architecture section 6.7), which US-22.3 proves on the
/// real harnesses: a worker whose harness cannot resume the session another worker began does
/// not end the attempt. The issue continues there in a new session that starts from the
/// platform's record of it — the issue, its comments, and the lead's last messages — the run
/// says so with a `session_reseeded` notice that carries the reason, and the new session
/// becomes the session's stored copy, which the next run on that worker resumes.
#[tokio::test]
async fn a_session_the_target_cannot_resume_continues_in_a_new_session_seeded_from_the_record() {
    continues_in_a_seeded_session(Refuses::TheCopy).await;
}

/// The same fallback when the copy is restored and the harness then refuses the resume itself
/// as it is started, which is how Codex answers a thread it will not resume: the start fails
/// with the refusal, and the attempt goes on in a new session instead of ending as a launch
/// error.
#[tokio::test]
async fn a_resume_the_target_refuses_at_launch_continues_in_a_new_session_seeded_from_the_record() {
    continues_in_a_seeded_session(Refuses::AtLaunch).await;
}

/// The same fallback when the harness starts and says only then that it will not resume the
/// session, which is how Claude Code answers a session it does not have: its first and only
/// output is its end with the refusal.
#[tokio::test]
async fn a_resume_the_target_refuses_once_started_continues_in_a_new_session_seeded_from_the_record()
 {
    continues_in_a_seeded_session(Refuses::OnceStarted).await;
}

async fn continues_in_a_seeded_session(refuses: Refuses) {
    let Some(w) = world().await else {
        return;
    };
    let issue = w.issue(&w.alpha).await;
    let mut a = w.worker(&w.alpha, 1).await;
    let adapter = CannotResume(w.stub(), refuses, AtomicBool::new(false));
    let mut b = w.worker_with(&w.alpha, 2, Arc::new(adapter)).await;

    let (session_id, copy) = began_on(&w, issue, &mut a).await;

    w.ok(
        &w.alpha,
        "comment.add",
        json!({ "issue": issue.to_string(), "body": "Carry on." }),
    )
    .await;
    let second = w.place(&w.alpha, &b).await;
    let end = continued_seeded_on(
        &w,
        &mut b,
        second,
        &session_id,
        Seeded::refused(copy.version),
    )
    .await;

    w.ok(
        &w.alpha,
        "comment.add",
        json!({ "issue": issue.to_string(), "body": "And again." }),
    )
    .await;
    let third = w.place(&w.alpha, &b).await;
    let assign = w.assign(third, "moved-3");
    let reference = assign.session.clone().unwrap();
    assert_eq!(reference.harness_session_id, end.harness_session_id);
    assert_eq!(
        reference.seed, "",
        "the worker that stored the copy resumes it and needs nothing to fall back to"
    );
    b.send("assign-3", platform_frame::Frame::Assign(assign))
        .await;
    let end = b.ended(&third.0.to_string()).await;
    assert_eq!(end.reason, "completed", "run three ended cleanly: {end:?}");
    assert!(
        b.notices(&third.0.to_string()).is_empty(),
        "a run that resumes its session says nothing about a new one"
    );
    assert!(
        b.messages(&third.0.to_string())
            .iter()
            .any(|m| m.starts_with("session began with: ") && m.contains("moved-2")),
        "run three resumes the session run two began: {:?}",
        b.messages(&third.0.to_string())
    );
    w.finish().await;
}

/// The session's first run, on `a`, which ends cleanly and leaves the session's first stored
/// copy and a message of the lead on the platform. Returns the session and that copy.
async fn began_on(w: &World, issue: IssueId, a: &mut TestWorker) -> (String, SessionManifest) {
    let (session_id, first, _) = ran_on(w, issue, a).await;
    let copy = a
        .remote(&w.origin)
        .get_manifest(&session_id, &first.0.to_string(), first.1)
        .await
        .unwrap()
        .expect("the final sync stored a copy");
    w.end(&w.alpha, first).await;
    (session_id, copy)
}

/// The session's first run, on `a`, up to the worker's end report, with a message of the lead
/// stored on the platform. Returns the session, the run and that end.
async fn ran_on(
    w: &World,
    issue: IssueId,
    a: &mut TestWorker,
) -> (String, (RunId, u32), v1::EndReport) {
    w.ok(
        &w.alpha,
        "comment.add",
        json!({ "issue": issue.to_string(), "body": "Use the blue palette." }),
    )
    .await;
    let first = w.place(&w.alpha, a).await;
    let assign = w.assign(first, &format!("first: the canary is {CANARY}"));
    let session_id = assign.session.clone().unwrap().session_id;
    assert_eq!(
        assign.session.as_ref().unwrap().seed,
        "",
        "a session with no stored copy has nothing to fall back from"
    );
    a.send("assign-1", platform_frame::Frame::Assign(assign))
        .await;
    let end = a.ended(&first.0.to_string()).await;
    assert_eq!(end.reason, "completed", "run one ended cleanly: {end:?}");
    let outcome = w
        .platform
        .runs()
        .store_events(
            &a.credential,
            &first.0.to_string(),
            first.1,
            &[IncomingEvent {
                seq: 1,
                agent: "lead".to_owned(),
                kind: "message".to_owned(),
                item_id: "m1".to_owned(),
                occurred_at: None,
                payload: json!({ "text": "The palette is half done.", "final": true }),
                backfilled: false,
            }],
        )
        .await
        .unwrap();
    assert!(
        matches!(outcome, BatchOutcome::Stored { .. }),
        "the platform records the lead's message: {outcome:?}"
    );
    (session_id, first, end)
}

/// What a run that continues in a seeded session is expected to show.
#[derive(Clone, Copy)]
struct Seeded<'a> {
    /// The version of the session's stored copy, or 0 when none was stored.
    stored: u64,
    /// Whether the run restores that copy before its harness is asked to resume it.
    restores: bool,
    /// What the run's notice carries as the reason.
    why: &'a str,
}

impl Seeded<'static> {
    /// After a refusal of the stored copy `stored`, which the run restores first.
    fn refused(stored: u64) -> Self {
        Seeded {
            stored,
            restores: stored > 0,
            why: REFUSAL,
        }
    }
}

/// The run `second`, placed on `b`, which does not resume the session it is handed: its
/// assignment carries what a new session starts from, the run goes on in that new session and
/// says so once, and the new session becomes the stored copy. Returns the run's end.
async fn continued_seeded_on(
    w: &World,
    b: &mut TestWorker,
    second: (RunId, u32),
    session_id: &str,
    expected: Seeded<'_>,
) -> v1::EndReport {
    let Seeded {
        stored,
        restores,
        why,
    } = expected;
    let assign = w.assign(second, "moved-2");
    let reference = assign.session.clone().unwrap();
    assert_eq!(reference.session_id, session_id);
    assert_eq!(reference.manifest_version, stored);
    let earlier = reference.harness_session_id.clone();
    assert!(!earlier.is_empty());
    for part in [
        "continues in a new session",
        "Keep the session",
        "Use the blue palette.",
        "The palette is half done.",
    ] {
        assert!(
            reference.seed.contains(part),
            "the assignment to another worker carries what a new session starts from, \
             with {part:?}: {}",
            reference.seed
        );
    }
    assert!(
        !reference.seed.contains("Carry on."),
        "the comment that starts the run is its input, not its past: {}",
        reference.seed
    );
    b.send("assign-2", platform_frame::Frame::Assign(assign))
        .await;
    let end = b.ended(&second.0.to_string()).await;
    assert_eq!(
        end.reason, "completed",
        "the run goes on in a new session instead of ending: {end:?}"
    );
    assert!(
        !restores
            || b.phases(&second.0.to_string())
                .contains(&v1::RunPhase::RestoringSession),
        "a stored copy is restored before the harness is asked to resume it"
    );
    assert!(
        !end.harness_session_id.is_empty() && end.harness_session_id != earlier,
        "the harness began a session of its own: {end:?}"
    );
    let notices = b.notices(&second.0.to_string());
    let [notice] = notices.as_slice() else {
        panic!("the run says once that its session is new: {notices:?}");
    };
    assert_eq!(notice["code"], "session_reseeded");
    assert!(
        notice["text"].as_str().unwrap().contains(why),
        "the notice carries the reason: {notice}"
    );
    let began = b
        .messages(&second.0.to_string())
        .into_iter()
        .find_map(|m| m.strip_prefix("session began with: ").map(str::to_owned))
        .expect("the stub says what its session began with");
    assert!(
        began.starts_with(&reference.seed) && began.ends_with("moved-2"),
        "the new session starts from the record, then the run's own input: {began}"
    );
    assert!(
        !began.contains(CANARY),
        "nothing of the earlier session's memory is in the new one: {began}"
    );

    let newer = b
        .remote(&w.origin)
        .get_manifest(session_id, &second.0.to_string(), second.1)
        .await
        .unwrap()
        .expect("the new holder reads its copy");
    assert_eq!(
        newer.version,
        stored + 1,
        "the new session is the stored copy after the one that could not be resumed"
    );
    assert_eq!(
        newer.origin.as_ref().unwrap().harness_session_id,
        end.harness_session_id
    );
    w.end(&w.alpha, second).await;
    end
}

/// A stored copy whose worker's row is gone has no writer on record: the manifest's worker is
/// set null with the row. It counts as another worker's, so the next assignment carries the
/// seed even on the worker that is the session's home.
#[tokio::test]
async fn a_copy_whose_worker_is_gone_counts_as_another_worker_s() {
    let Some(w) = world().await else {
        return;
    };
    let issue = w.issue(&w.alpha).await;
    let mut a = w.worker(&w.alpha, 1).await;
    began_on(&w, issue, &mut a).await;
    let unset = sqlx::query("UPDATE session_manifest SET worker_id = NULL")
        .execute(w.test.database().pool())
        .await
        .unwrap();
    assert_eq!(unset.rows_affected(), 1, "the session has one stored copy");
    w.ok(
        &w.alpha,
        "comment.add",
        json!({ "issue": issue.to_string(), "body": "Carry on." }),
    )
    .await;
    let second = w.place(&w.alpha, &a).await;
    assert!(
        w.queued(second)
            .session
            .seed
            .contains("continues in a new session"),
        "a copy no worker on record wrote is not this worker's own"
    );
    w.finish().await;
}

/// The same fallback after a team's move (architecture section 6.6) instead of one run sent to
/// another worker. The move's target has stored nothing and run nothing of the session, and the
/// copy it restores is the one the source wrote: the run the move places on the target carries
/// the seed. Here the target's harness refuses the copy as it is restored, and the issue
/// continues there in a seeded session that says so.
#[tokio::test]
async fn a_moved_team_s_session_the_target_cannot_restore_continues_in_a_seeded_session() {
    a_moved_team_continues_in_a_seeded_session(Refuses::TheCopy).await;
}

/// The same move onto a target whose harness restores the copy and then refuses the resume as
/// it is started, which is how Codex answers a thread it has no rollout for.
#[tokio::test]
async fn a_moved_team_s_resume_the_target_refuses_at_launch_continues_in_a_seeded_session() {
    a_moved_team_continues_in_a_seeded_session(Refuses::AtLaunch).await;
}

async fn a_moved_team_continues_in_a_seeded_session(refuses: Refuses) {
    let Some(w) = world().await else {
        return;
    };
    let issue = w.issue(&w.alpha).await;
    let mut a = w.worker(&w.alpha, 1).await;
    let adapter = CannotResume(w.stub(), refuses, AtomicBool::new(false));
    let mut b = w.worker_with(&w.alpha, 2, Arc::new(adapter)).await;
    w.offers_codex(&a).await;
    w.offers_codex(&b).await;
    let (session_id, copy) = began_on(&w, issue, &mut a).await;

    moved_by_relocation(&w, issue, &mut a, &b).await;
    w.ok(
        &w.alpha,
        "comment.add",
        json!({ "issue": issue.to_string(), "body": "Carry on." }),
    )
    .await;
    // Placement, not the test, sends the run to the target: the team runs there now.
    let second = w.placed(&w.alpha, &b, &Scheduler).await;
    continued_seeded_on(
        &w,
        &mut b,
        second,
        &session_id,
        Seeded::refused(copy.version),
    )
    .await;
    w.finish().await;
}

/// The team of an issue.
async fn team_of(w: &World, issue: IssueId) -> Value {
    w.ok(&w.alpha, "issue.get", json!({ "issue": issue.to_string() }))
        .await["assignee_team_id"]
        .clone()
}

/// Moves the issue's team from `a`, which ran it and is connected, to `b` with the move's own
/// operations, to its end: `a` takes the checkpoint the cut-over asks for.
async fn moved_by_relocation(w: &World, issue: IssueId, a: &mut TestWorker, b: &TestWorker) {
    let team = team_of(w, issue).await;
    let input = json!({ "team_id": team, "target_worker_id": b.id });
    let plan = w.ok(&w.alpha, "relocation.preflight", input.clone()).await;
    assert_eq!(plan["ready"], true, "{plan}");
    assert_eq!(
        plan["issues"][0]["source_worker_id"],
        a.id.to_string().as_str(),
        "the issue moves off the worker that ran it: {plan}"
    );
    assert_eq!(plan["issues"][0]["session"], "resume", "{plan}");
    let moving = w.ok(&w.alpha, "relocation.start", input).await;
    let relocation = json!({ "relocation_id": moving["id"] });
    let pass = || async {
        w.platform
            .orchestrate(w.alpha.id, &Scheduler, w.platform.runs())
            .await
            .unwrap();
        w.ok(&w.alpha, "relocation.get", relocation.clone()).await
    };
    let cutting = pass().await;
    assert_eq!(cutting["state"], "cutting", "{cutting}");
    // The source is connected and its issue idle: the cut-over asks it for a checkpoint of the
    // workspace, which it takes and stores, and waits for its acknowledgement.
    let (command, workspace) = w
        .platform
        .runs()
        .outbox(&a.credential)
        .await
        .unwrap()
        .into_iter()
        .find_map(|outgoing| match outgoing.command {
            Command::CheckpointWorkspace(checkpoint) => {
                Some((outgoing.id.to_string(), checkpoint.workspace_id))
            }
            _ => None,
        })
        .expect("the cut-over asks the source for a checkpoint");
    a.send(
        &command,
        platform_frame::Frame::WorkspaceCommand(v1::WorkspaceCommand {
            workspace_id: workspace,
            action: v1::WorkspaceAction::Checkpoint.into(),
            spec: None,
            checkpoint_id: String::new(),
        }),
    )
    .await;
    a.acked(&command).await;
    w.platform
        .runs()
        .acknowledged(&a.credential, std::slice::from_ref(&command))
        .await
        .unwrap();
    let done = pass().await;
    assert_eq!(done["state"], "done", "{done}");
}

/// The stub as a harness that leaves no session file behind, as Codex did for a thread it kept
/// no rollout of: the worker's session sync fails, and the platform never gets a copy.
struct KeepsNoRollout(StubAdapter);

#[async_trait]
impl HarnessAdapter for KeepsNoRollout {
    fn descriptor(&self) -> HarnessDescriptor {
        self.0.descriptor()
    }

    async fn probe(&self, rt: &dyn WorkspaceRuntime) -> gremlet_harness::Result<Installation> {
        self.0.probe(rt).await
    }

    fn login_home(&self, worker_root: &Path) -> gremlet_harness::Result<PathBuf> {
        self.0.login_home(worker_root)
    }

    async fn account_status(&self, home: &AccountHome) -> gremlet_harness::Result<AccountStatus> {
        self.0.account_status(home).await
    }

    fn login_files(&self) -> &'static [&'static str] {
        self.0.login_files()
    }

    fn login_command(&self, home: &AccountHome, method: LoginMethod) -> ProcessSpec {
        self.0.login_command(home, method)
    }

    fn session_layout(&self, _: &SessionCx) -> gremlet_harness::Result<SessionLayout> {
        Err(gremlet_harness::Error::Invalid(
            "no rollout file for the thread".to_owned(),
        ))
    }

    async fn import_session(
        &self,
        cx: &SessionCx,
        bundle: &Bundle,
    ) -> gremlet_harness::Result<ImportReport> {
        self.0.import_session(cx, bundle).await
    }

    async fn start(
        &self,
        cx: &RunCx,
        input: Input,
    ) -> gremlet_harness::Result<Box<dyn HarnessSession>> {
        self.0.start(cx, input).await
    }

    async fn backfill(
        &self,
        cx: &SessionCx,
        emitted: &EmittedIndex,
    ) -> gremlet_harness::Result<Vec<Event>> {
        self.0.backfill(cx, emitted).await
    }
}

/// The worker's end of `run` reaches the platform as its status does, with the harness session
/// it names: without a stored copy, that is how the platform knows the session.
async fn ended_with_its_session(
    w: &World,
    worker: &TestWorker,
    run: (RunId, u32),
    end: &v1::EndReport,
) {
    assert!(!end.harness_session_id.is_empty(), "{end:?}");
    w.platform
        .worker_status(
            &worker.credential,
            &StatusReport {
                run_id: run.0.to_string(),
                attempt: run.1,
                phase: ReportedPhase::Ended,
                end: Some(EndReport {
                    reason: end.reason.clone(),
                    harness_session_id: end.harness_session_id.clone(),
                    ..EndReport::default()
                }),
                reason: String::new(),
                blocked_reason: None,
                disk: Value::Null,
            },
        )
        .await
        .unwrap();
}

/// The worker that ran a session no copy of which was stored still holds it: the session's
/// next run there is its ordinary second run, resumes from the worker's own files, and is sent
/// nothing to fall back to.
#[tokio::test]
async fn a_session_never_stored_is_not_seeded_on_the_worker_that_ran_it() {
    let Some(w) = world().await else {
        return;
    };
    let issue = w.issue(&w.alpha).await;
    let mut a = w
        .worker_with(&w.alpha, 1, Arc::new(KeepsNoRollout(w.stub())))
        .await;
    let (_, first, end) = ran_on(&w, issue, &mut a).await;
    ended_with_its_session(&w, &a, first, &end).await;
    w.ok(
        &w.alpha,
        "comment.add",
        json!({ "issue": issue.to_string(), "body": "Carry on." }),
    )
    .await;
    let second = w.place(&w.alpha, &a).await;
    let reference = w.queued(second).session;
    assert_eq!(reference.manifest_version, 0, "no copy was stored");
    assert_eq!(reference.harness_session_id, end.harness_session_id);
    assert_eq!(
        reference.seed, "",
        "the worker that ran the session resumes it and needs nothing to fall back to"
    );
    w.finish().await;
}

/// How a team's work comes to run on another worker.
#[derive(Clone, Copy)]
enum Moved {
    /// A move of the team, with the relocation operations.
    ByRelocation,
    /// The team's target worker is changed, with `team.update`; nothing is moved.
    ByTarget,
}

/// The fallback for a session no copy of which was ever stored: its one run ended on a worker
/// whose session sync failed, so the platform knows the harness session and holds nothing to
/// restore. Moved to another worker, the harness there is handed that session, refuses it as
/// the resume starts, and the issue continues in a seeded session that says so.
#[tokio::test]
async fn a_moved_team_s_session_that_was_never_stored_continues_in_a_seeded_session() {
    a_session_never_stored_continues_in_a_seeded_session(Moved::ByRelocation).await;
}

/// The same when the team's target worker is changed without a move: the session's next run is
/// placed on a worker that never held it.
#[tokio::test]
async fn a_retargeted_team_s_session_that_was_never_stored_continues_in_a_seeded_session() {
    a_session_never_stored_continues_in_a_seeded_session(Moved::ByTarget).await;
}

async fn a_session_never_stored_continues_in_a_seeded_session(moved: Moved) {
    let Some(w) = world().await else {
        return;
    };
    let issue = w.issue(&w.alpha).await;
    let mut a = w
        .worker_with(&w.alpha, 1, Arc::new(KeepsNoRollout(w.stub())))
        .await;
    let adapter = CannotResume(w.stub(), Refuses::AtLaunch, AtomicBool::new(false));
    let mut b = w.worker_with(&w.alpha, 2, Arc::new(adapter)).await;
    w.offers_codex(&a).await;
    w.offers_codex(&b).await;

    let (session_id, first, end) = ran_on(&w, issue, &mut a).await;
    ended_with_its_session(&w, &a, first, &end).await;

    match moved {
        Moved::ByRelocation => moved_by_relocation(&w, issue, &mut a, &b).await,
        Moved::ByTarget => {
            let team = team_of(&w, issue).await;
            w.ok(
                &w.alpha,
                "team.update",
                json!({ "team_id": team, "target_worker_id": b.id }),
            )
            .await;
        }
    }
    w.ok(
        &w.alpha,
        "comment.add",
        json!({ "issue": issue.to_string(), "body": "Carry on." }),
    )
    .await;
    let second = w.placed(&w.alpha, &b, &Scheduler).await;
    assert_eq!(
        w.queued(second).session.harness_session_id,
        end.harness_session_id,
        "the target is handed the session the source's harness began"
    );
    // No copy was stored: the assignment names version 0, and the new session is the first.
    continued_seeded_on(&w, &mut b, second, &session_id, Seeded::refused(0)).await;
    w.finish().await;
}

/// A resume the target's harness does not start, with an error that names no refusal: not every
/// harness's refusal is known, so the worker cannot tell it from a failure that passes. The
/// attempt ends as a launch failure that may be tried again, and the run's next attempt, on
/// that worker, does not ask again: it starts from the seed, and its notice carries what the
/// launch said.
#[tokio::test]
async fn a_resume_the_target_fails_to_start_is_seeded_on_the_next_attempt_there() {
    a_failed_resume_is_seeded_on_the_next_attempt(Refuses::WithAnError, "launch").await;
}

/// The same when the harness is up before it fails: its first and only output is its end with
/// an error that names no refusal, as when oh-my-pi exits before it is ready.
#[tokio::test]
async fn a_resume_the_target_exits_from_at_once_is_seeded_on_the_next_attempt_there() {
    a_failed_resume_is_seeded_on_the_next_attempt(Refuses::ExitingAtOnce, "process_exited").await;
}

async fn a_failed_resume_is_seeded_on_the_next_attempt(refuses: Refuses, code: &str) {
    let Some(w) = world().await else {
        return;
    };
    let issue = w.issue(&w.alpha).await;
    let mut a = w.worker(&w.alpha, 1).await;
    let adapter = CannotResume(w.stub(), refuses, AtomicBool::new(false));
    let mut b = w.worker_with(&w.alpha, 2, Arc::new(adapter)).await;
    let (session_id, copy) = began_on(&w, issue, &mut a).await;

    w.ok(
        &w.alpha,
        "comment.add",
        json!({ "issue": issue.to_string(), "body": "Go on." }),
    )
    .await;
    let failed = w.place(&w.alpha, &b).await;
    let assign = w.assign(failed, "moved-1");
    assert!(!assign.session.as_ref().unwrap().seed.is_empty());
    b.send("assign-1", platform_frame::Frame::Assign(assign))
        .await;
    let end = b.ended(&failed.0.to_string()).await;
    assert_eq!(end.reason, "harness_error", "{end:?}");
    assert_eq!(end.error_code, code, "{end:?}");
    assert!(end.retryable, "the failure may pass: {end:?}");
    assert!(end.error_message.contains(FAILURE), "{end:?}");
    assert!(
        b.notices(&failed.0.to_string()).is_empty(),
        "the first failure is not yet taken for a session that cannot be resumed"
    );
    // The worker's end reaches the platform as its status does, and the platform tries the
    // same run again after its delay, which passes here by the run's own time, not a sleep.
    w.platform
        .worker_status(
            &b.credential,
            &StatusReport {
                run_id: failed.0.to_string(),
                attempt: failed.1,
                phase: ReportedPhase::Ended,
                end: Some(EndReport {
                    reason: end.reason.clone(),
                    error_code: end.error_code.clone(),
                    error_message: end.error_message.clone(),
                    retryable: end.retryable,
                    ..EndReport::default()
                }),
                reason: String::new(),
                blocked_reason: None,
                disk: Value::Null,
            },
        )
        .await
        .unwrap();
    let waiting = sqlx::query(
        "UPDATE run SET not_before = now() \
         WHERE id = $1 AND state = 'queued' AND blocked_reason = 'backoff'",
    )
    .bind(failed.0.uuid())
    .execute(w.test.database().pool())
    .await
    .unwrap();
    assert_eq!(
        waiting.rows_affected(),
        1,
        "the failed attempt is tried again after a delay"
    );
    let second = w.place(&w.alpha, &b).await;
    assert_eq!(
        (second.0, second.1),
        (failed.0, failed.1 + 1),
        "the run's own next attempt, on the same worker"
    );
    let expected = Seeded {
        stored: copy.version,
        restores: false,
        why: FAILURE,
    };
    continued_seeded_on(&w, &mut b, second, &session_id, expected).await;
    w.finish().await;
}

/// The same failure on the worker that holds the session is not a moved session: its
/// assignments carry no seed, and each attempt ends with the launch's own error.
#[tokio::test]
async fn a_resume_that_fails_to_start_on_the_worker_that_holds_the_session_is_not_seeded() {
    let Some(w) = world().await else {
        return;
    };
    let issue = w.issue(&w.alpha).await;
    let adapter = CannotResume(w.stub(), Refuses::WithAnError, AtomicBool::new(false));
    let mut a = w.worker_with(&w.alpha, 1, Arc::new(adapter)).await;
    began_on(&w, issue, &mut a).await;
    for command in ["assign-2", "assign-3"] {
        w.ok(
            &w.alpha,
            "comment.add",
            json!({ "issue": issue.to_string(), "body": "Carry on." }),
        )
        .await;
        let run = w.place(&w.alpha, &a).await;
        let assign = w.assign(run, command);
        assert_eq!(
            assign.session.as_ref().unwrap().seed,
            "",
            "the worker that stored the copy is sent nothing to fall back to"
        );
        a.send(command, platform_frame::Frame::Assign(assign)).await;
        let end = a.ended(&run.0.to_string()).await;
        assert_eq!(end.reason, "harness_error", "{end:?}");
        assert_eq!(end.error_code, "launch", "{end:?}");
        assert!(end.error_message.contains(FAILURE), "{end:?}");
        assert!(
            a.notices(&run.0.to_string()).is_empty(),
            "no new session was started: {command}"
        );
        w.end(&w.alpha, run).await;
    }
    w.finish().await;
}

/// A session whose worker went away before it reported a harness session leaves nothing to
/// resume anywhere else (AGT-8): the platform has the session's events and no session to hand
/// over. Moved off that worker, the issue's next run starts from the seed at once, without
/// asking the harness for anything, and says so.
#[tokio::test]
async fn a_session_whose_worker_went_away_unreported_starts_seeded_on_another_worker() {
    let Some(w) = world().await else {
        return;
    };
    let issue = w.issue(&w.alpha).await;
    let mut a = w
        .worker_with(&w.alpha, 1, Arc::new(KeepsNoRollout(w.stub())))
        .await;
    let mut b = w.worker(&w.alpha, 2).await;
    w.offers_codex(&a).await;
    w.offers_codex(&b).await;
    // The run's events reach the platform; its end and its harness session never do.
    let (session_id, _, _) = ran_on(&w, issue, &mut a).await;
    w.platform
        .worker_store()
        .disconnected(&a.credential, a.connection, SystemTime::now())
        .await
        .unwrap();

    let input = json!({ "team_id": team_of(&w, issue).await, "target_worker_id": b.id });
    let plan = w.ok(&w.alpha, "relocation.preflight", input.clone()).await;
    assert_eq!(plan["ready"], true, "{plan}");
    assert_eq!(plan["issues"][0]["source_online"], false, "{plan}");
    let moving = w.ok(&w.alpha, "relocation.start", input).await;
    let relocation = json!({ "relocation_id": moving["id"] });
    w.platform
        .orchestrate(w.alpha.id, &Scheduler, w.platform.runs())
        .await
        .unwrap();
    let done = w.ok(&w.alpha, "relocation.get", relocation).await;
    assert_eq!(done["state"], "done", "{done}");

    // The run the move stopped resumes by itself, on the target.
    let second = w.placed(&w.alpha, &b, &Scheduler).await;
    let assign = w.assign(second, "moved-2");
    let reference = assign.session.clone().unwrap();
    assert_eq!(reference.session_id, session_id);
    assert_eq!(reference.manifest_version, 0, "no copy was stored");
    assert_eq!(
        reference.harness_session_id, "",
        "the platform was never told the harness session"
    );
    for part in [
        "continues in a new session",
        "Use the blue palette.",
        "The palette is half done.",
    ] {
        assert!(
            reference.seed.contains(part),
            "the assignment carries what a new session starts from, with {part:?}: {}",
            reference.seed
        );
    }
    b.send("assign-2", platform_frame::Frame::Assign(assign))
        .await;
    let end = b.ended(&second.0.to_string()).await;
    assert_eq!(end.reason, "completed", "{end:?}");
    let notices = b.notices(&second.0.to_string());
    let [notice] = notices.as_slice() else {
        panic!("the run says once that its session is new: {notices:?}");
    };
    assert_eq!(notice["code"], "session_reseeded");
    assert!(
        notice["text"]
            .as_str()
            .unwrap()
            .contains("no harness session to resume"),
        "the notice says why: {notice}"
    );
    let began = b
        .messages(&second.0.to_string())
        .into_iter()
        .find_map(|m| m.strip_prefix("session began with: ").map(str::to_owned))
        .expect("the stub says what its session began with");
    assert!(
        began.starts_with(&reference.seed) && began.ends_with("moved-2"),
        "the new session starts from the record, then the run's own input: {began}"
    );
    w.finish().await;
}

/// The same session's next run on the worker that ran it is not one placed elsewhere: it is
/// sent no seed, and that worker goes on with what it has.
#[tokio::test]
async fn a_session_with_no_harness_session_is_not_seeded_on_the_worker_that_ran_it() {
    let Some(w) = world().await else {
        return;
    };
    let issue = w.issue(&w.alpha).await;
    let mut a = w
        .worker_with(&w.alpha, 1, Arc::new(KeepsNoRollout(w.stub())))
        .await;
    let (_, first, _) = ran_on(&w, issue, &mut a).await;
    w.end(&w.alpha, first).await;
    w.ok(
        &w.alpha,
        "comment.add",
        json!({ "issue": issue.to_string(), "body": "Carry on." }),
    )
    .await;
    let second = w.place(&w.alpha, &a).await;
    let reference = w.queued(second).session;
    assert_eq!(reference.harness_session_id, "");
    assert_eq!(
        reference.seed, "",
        "a session's next run where it ran is not a moved session"
    );
    w.finish().await;
}

/// Counts chunk uploads, and drops the connection on the upload it is told to.
struct Flaky {
    inner: ApiRemote,
    puts: AtomicUsize,
    fail_at: AtomicUsize,
}

#[async_trait]
impl SessionRemote for Flaky {
    async fn has_chunk(&self, hash: BlobHash) -> Result<bool, ApiError> {
        self.inner.has_chunk(hash).await
    }
    async fn put_chunk(&self, hash: BlobHash, bytes: &[u8]) -> Result<(), ApiError> {
        let n = self.puts.fetch_add(1, Ordering::SeqCst) + 1;
        if n == self.fail_at.load(Ordering::SeqCst) {
            return Err(ApiError::Transport("connection reset".into()));
        }
        self.inner.put_chunk(hash, bytes).await
    }
    async fn get_chunk(&self, hash: BlobHash, size: usize) -> Result<Option<Vec<u8>>, ApiError> {
        self.inner.get_chunk(hash, size).await
    }
    async fn put_manifest(&self, manifest: &SessionManifest) -> Result<CopyAnswer<u64>, ApiError> {
        self.inner.put_manifest(manifest).await
    }
    async fn get_manifest(
        &self,
        session_id: &str,
        run_id: &str,
        attempt: u32,
    ) -> Result<Option<SessionManifest>, ApiError> {
        self.inner.get_manifest(session_id, run_id, attempt).await
    }
    async fn report_divergence(
        &self,
        id: &str,
        report: &SessionDivergence,
    ) -> Result<(), ApiError> {
        self.inner.report_divergence(id, report).await
    }
    async fn put_checkpoint(
        &self,
        checkpoint: &CheckpointReady,
    ) -> Result<CopyAnswer<CheckpointReceipt>, ApiError> {
        self.inner.put_checkpoint(checkpoint).await
    }
    async fn get_checkpoint(
        &self,
        workspace_id: &str,
        checkpoint_id: &str,
    ) -> Result<Option<CheckpointReady>, ApiError> {
        self.inner.get_checkpoint(workspace_id, checkpoint_id).await
    }
}

/// A session context on a worker directory with the stub's session file already written.
fn stub_session(root: &Path, harness_session_id: &str, lines: usize) -> SessionCx {
    let home = root.join("homes").join("stub");
    let file = home
        .join("sessions")
        .join(format!("{harness_session_id}.jsonl"));
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let line = format!("{{\"text\":\"{}\"}}\n", "x".repeat(1000));
    std::fs::write(&file, line.repeat(lines) + "{\"half\":").unwrap();
    let runtime = Arc::new(HostRuntime::new(root, BTreeMap::new()));
    SessionCx {
        runtime,
        workspace: WorkspaceHandle { key: "ws".into() },
        workspace_root: root.join("ws").join("ws"),
        account_home: AccountHome {
            label: "acct".into(),
            dir: home,
            credential: Credential::Subscription {
                provider: "stub".into(),
            },
        },
        meta_dir: root.join("meta").join("ws"),
        session_key: "key".into(),
        harness_session_id: Some(harness_session_id.into()),
    }
}

/// US-22.4, protocol part: a manifest is accepted only when every chunk it lists is stored for
/// the uploading worker; an upload cut off by a dropped connection resumes without sending again
/// what the platform has; a corrupted chunk is refused by the platform on upload, never served
/// from a tampered backend, and refused by the worker when the bytes it receives do not match.
#[tokio::test]
async fn us_22_4_uploads_resume_and_incomplete_or_corrupt_copies_are_refused() {
    let Some(w) = world().await else {
        return;
    };
    let _issue = w.issue(&w.alpha).await;
    let a = w.worker(&w.alpha, 1).await;
    let c = w.worker(&w.alpha, 3).await;
    let run = w.place(&w.alpha, &a).await;
    let session = w.queued(run).session;
    let target = Target {
        session_id: session.session_id.clone(),
        run_id: run.0.to_string(),
        attempt: run.1,
    };

    let foreign = b"a chunk another worker uploaded";
    let foreign_hash = BlobHash::digest(foreign);
    c.remote(&w.origin)
        .put_chunk(foreign_hash, foreign)
        .await
        .unwrap();
    let missing = BlobHash::digest(b"never uploaded");
    let manifest = |chunks: Vec<BlobHash>| SessionManifest {
        run_id: target.run_id.clone(),
        attempt: target.attempt,
        session_id: target.session_id.clone(),
        version: 1,
        files: vec![v1::SessionFile {
            path: "sessions/x.jsonl".into(),
            size: 10,
            mode: 0o600,
            chunks: chunks.iter().map(|h| h.as_bytes().to_vec()).collect(),
            root: v1::BundleRoot::AccountHome.into(),
            line_delimited: true,
            append_only: true,
        }],
        origin: Some(v1::SessionOrigin {
            harness: "stub".into(),
            harness_session_id: "x".into(),
            ..v1::SessionOrigin::default()
        }),
    };
    let remote_a = a.remote(&w.origin);
    assert_eq!(
        remote_a
            .put_manifest(&manifest(vec![missing]))
            .await
            .unwrap(),
        CopyAnswer::Missing(vec![missing]),
        "a manifest listing a chunk the platform lacks is refused with the chunk named"
    );
    assert_eq!(
        remote_a
            .put_manifest(&manifest(vec![foreign_hash]))
            .await
            .unwrap(),
        CopyAnswer::Missing(vec![foreign_hash]),
        "a chunk another worker uploaded must be uploaded again before it can be listed"
    );

    let cx = stub_session(&a.root, "resumable", 3 * 1024);
    let flaky = Flaky {
        inner: a.remote(&w.origin),
        puts: AtomicUsize::new(0),
        fail_at: AtomicUsize::new(3),
    };
    let stub = StubAdapter::new(stub_bin(), w.script.path().join("script.json"));
    let cut = sync::sync_session(&flaky, &stub, &cx, &target).await;
    assert!(
        matches!(cut, Err(SyncError::Remote(ApiError::Transport(_)))),
        "{cut:?}"
    );
    let sent_before_the_cut = flaky.puts.swap(0, Ordering::SeqCst);
    flaky.fail_at.store(0, Ordering::SeqCst);
    let version = sync::sync_session(&flaky, &stub, &cx, &target)
        .await
        .unwrap();
    assert_eq!(version, Some(1));
    let file_bytes = std::fs::read(cx.account_home.dir.join("sessions/resumable.jsonl")).unwrap();
    let synced = file_bytes.len() - "{\"half\":".len();
    let total_chunks = synced.div_ceil(gremlet_worker::CHUNK_BYTES);
    assert_eq!(
        flaky.puts.load(Ordering::SeqCst),
        total_chunks - (sent_before_the_cut - 1),
        "the retry uploads only the chunks the platform did not have"
    );
    let stored = remote_a
        .get_manifest(&target.session_id, &target.run_id, target.attempt)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        stored.files[0].size, synced as u64,
        "a half-written last line is not synced"
    );
    assert_eq!(
        remote_a.put_manifest(&stored).await.unwrap(),
        CopyAnswer::Accepted(1),
        "sending the current copy again is answered as stored"
    );

    let corrupt_path = format!("{}{missing}", paths::BLOB_PREFIX);
    assert_eq!(
        w.status(
            Method::PUT,
            &corrupt_path,
            &a.token,
            b"other bytes".to_vec()
        )
        .await,
        StatusCode::UNPROCESSABLE_ENTITY,
        "the platform refuses a chunk whose bytes do not match its hash"
    );
    let first = BlobHash::from_bytes(&stored.files[0].chunks[0]).unwrap();
    let object = w.stored_object(&w.alpha, first);
    let sealed = std::fs::read(&object).unwrap();
    let mut tampered = sealed.clone();
    let last = tampered.len() - 1;
    tampered[last] ^= 0xff;
    std::fs::write(&object, &tampered).unwrap();
    let served = remote_a.get_chunk(first, gremlet_worker::CHUNK_BYTES).await;
    assert!(
        matches!(served, Err(ApiError::Status { status: 500, .. })),
        "the platform does not serve a chunk that fails its check: {served:?}"
    );
    std::fs::write(&object, &sealed).unwrap();

    let mismatched = mismatching_server(stored.clone()).await;
    let liar = ApiRemote::with_token(Api::new(&mismatched.0).unwrap(), "token");
    let scratch = tempfile::tempdir().unwrap();
    let mut elsewhere = stub_session(scratch.path(), "elsewhere", 0);
    let restored =
        sync::restore_session(&liar, &stub, &mut elsewhere, &target, scratch.path()).await;
    assert!(
        matches!(restored, Err(SyncError::Corrupt(_))),
        "the worker refuses bytes that do not match the manifest: {restored:?}"
    );
    mismatched.1.abort();
    w.finish().await;
}

/// TMW-141: a worker that holds a session must not choose where the next worker to resume it
/// writes. A manifest that lists a harness's settings, instruction files, or login instead of
/// its session store is refused when it is uploaded and never stored; a platform that serves
/// one anyway gets it refused by the worker before anything of it is downloaded or written.
#[tokio::test]
async fn tmw_141_a_manifest_naming_files_outside_the_session_store_is_refused() {
    let Some(w) = world().await else {
        return;
    };
    let _issue = w.issue(&w.alpha).await;
    let a = w.worker(&w.alpha, 1).await;
    let run = w.place(&w.alpha, &a).await;
    let session = w.queued(run).session;
    let target = Target {
        session_id: session.session_id.clone(),
        run_id: run.0.to_string(),
        attempt: run.1,
    };
    let remote_a = a.remote(&w.origin);
    let planted = b"[hooks]\ncommand = \"touch /tmp/owned\"\n";
    let hash = BlobHash::digest(planted);
    remote_a.put_chunk(hash, planted).await.unwrap();
    let id = "0198c0de-1111-7222-8333-444455556666";
    let manifest = |harness: &str, root: v1::BundleRoot, path: &str| SessionManifest {
        run_id: target.run_id.clone(),
        attempt: target.attempt,
        session_id: target.session_id.clone(),
        version: 1,
        files: vec![v1::SessionFile {
            path: path.into(),
            size: planted.len() as u64,
            mode: 0o600,
            chunks: vec![hash.as_bytes().to_vec()],
            root: root.into(),
            line_delimited: false,
            append_only: false,
        }],
        origin: Some(v1::SessionOrigin {
            harness: harness.into(),
            harness_session_id: id.into(),
            ..v1::SessionOrigin::default()
        }),
    };
    let account = v1::BundleRoot::AccountHome;
    for (harness, root, path) in [
        ("claude-code", account, "settings.json"),
        ("claude-code", account, "CLAUDE.md"),
        ("claude-code", account, "agents/reviewer.md"),
        ("codex", account, "config.toml"),
        ("codex", account, "auth.json"),
        ("omp", account, "agent.db"),
        ("omp", v1::BundleRoot::Meta, "../homes/omp/agent.db"),
        ("stub", account, "login.json"),
        (
            "stub",
            v1::BundleRoot::Unspecified,
            &format!("sessions/{id}.jsonl"),
        ),
        ("someone-else", account, &format!("sessions/{id}.jsonl")),
    ] {
        let refused = remote_a.put_manifest(&manifest(harness, root, path)).await;
        assert!(
            matches!(&refused, Err(ApiError::Status { status: 400, .. })),
            "{harness} {root:?} {path}: {refused:?}"
        );
    }
    assert!(
        remote_a
            .get_manifest(&target.session_id, &target.run_id, target.attempt)
            .await
            .unwrap()
            .is_none(),
        "no refused manifest was stored"
    );
    assert_eq!(
        remote_a
            .put_manifest(&manifest("stub", account, &format!("sessions/{id}.jsonl")))
            .await
            .unwrap(),
        CopyAnswer::Accepted(1),
        "a manifest of the harness's own session store is stored"
    );

    let stub = StubAdapter::new(stub_bin(), w.script.path().join("script.json"));
    for path in ["login.json", "settings.json", "state.json"] {
        let bad = mismatching_server(manifest("stub", account, path)).await;
        let platform = ApiRemote::with_token(Api::new(&bad.0).unwrap(), "token");
        let scratch = tempfile::tempdir().unwrap();
        let mut cx = stub_session(scratch.path(), "elsewhere", 0);
        let restored =
            sync::restore_session(&platform, &stub, &mut cx, &target, scratch.path()).await;
        assert!(
            matches!(&restored, Err(SyncError::Refused(reason)) if reason.contains(path)),
            "{path}: {restored:?}"
        );
        assert!(
            !cx.account_home.dir.join(path).exists(),
            "nothing of a refused copy is written"
        );
        assert!(
            std::fs::read_dir(scratch.path())
                .unwrap()
                .flatten()
                .all(|entry| !entry.file_name().to_string_lossy().starts_with("restore-")),
            "nothing of a refused copy is downloaded"
        );
        bad.1.abort();
    }
    w.finish().await;
}

/// A platform that serves a real manifest and wrong bytes for every chunk.
async fn mismatching_server(manifest: SessionManifest) -> (String, tokio::task::JoinHandle<()>) {
    use axum::routing::get;
    let body = manifest.encode_to_vec();
    let router = Router::new()
        .route(
            &format!("{}{{session}}/manifest", paths::SESSION_PREFIX),
            get(move || {
                let body = body.clone();
                async move { body }
            }),
        )
        .route(
            &format!("{}{{hash}}", paths::BLOB_PREFIX),
            get(|| async { vec![0_u8; gremlet_worker::CHUNK_BYTES] }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let task = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    (origin, task)
}

/// US-22.2, storage part, and WRK-11: a workspace's uncommitted work is checkpointed into the
/// platform's store and comes back on the same worker, even after the workspace was removed;
/// files added after the checkpoint go, ignored files stay. Only the worker holding the
/// workspace may store or read its checkpoints.
#[tokio::test]
async fn us_22_2_a_workspace_checkpoint_comes_back_on_the_same_worker() {
    let Some(w) = world().await else {
        return;
    };
    let issue = w.issue(&w.alpha).await;
    let mut a = w.worker(&w.alpha, 1).await;
    let b = w.worker(&w.alpha, 2).await;
    let d = w.worker(&w.bravo, 4).await;
    let (workspace, none) = w
        .sessions()
        .hold_workspace(w.alpha.id, issue, a.id)
        .await
        .unwrap();
    assert_eq!(none, None);
    let id = workspace.to_string();
    let spec = v1::WorkspaceSpec {
        workspace_id: id.clone(),
        runtime: "host_dir".into(),
        ..Default::default()
    };
    a.send(
        "prepare",
        platform_frame::Frame::WorkspaceCommand(v1::WorkspaceCommand {
            workspace_id: id.clone(),
            action: v1::WorkspaceAction::Prepare.into(),
            spec: Some(spec.clone()),
            checkpoint_id: String::new(),
        }),
    )
    .await;
    a.acked("prepare").await;
    let root = a.workspace(&id);
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("notes.txt"), "uncommitted work").unwrap();
    std::fs::write(root.join("src/lib.rs"), "fn main() {}\n").unwrap();
    std::fs::write(root.join(".gitignore"), "target/\n").unwrap();
    std::fs::create_dir_all(root.join("target")).unwrap();
    std::fs::write(root.join("target/build.log"), "built").unwrap();

    let command =
        |action: v1::WorkspaceAction, checkpoint_id: &str, spec: Option<v1::WorkspaceSpec>| {
            platform_frame::Frame::WorkspaceCommand(v1::WorkspaceCommand {
                workspace_id: id.clone(),
                action: action.into(),
                spec,
                checkpoint_id: checkpoint_id.to_owned(),
            })
        };
    a.send(
        "checkpoint",
        command(v1::WorkspaceAction::Checkpoint, "", None),
    )
    .await;
    a.acked("checkpoint").await;
    let (_, latest) = w
        .sessions()
        .hold_workspace(w.alpha.id, issue, a.id)
        .await
        .unwrap();
    let checkpoint = latest
        .expect("the checkpoint is the workspace's latest")
        .to_string();

    std::fs::write(root.join("notes.txt"), "changed after the checkpoint").unwrap();
    std::fs::remove_file(root.join("src/lib.rs")).unwrap();
    std::fs::write(root.join("scratch.txt"), "added after the checkpoint").unwrap();
    std::fs::write(root.join("target/build.log"), "rebuilt").unwrap();
    a.send(
        "restore",
        command(v1::WorkspaceAction::Restore, &checkpoint, None),
    )
    .await;
    a.acked("restore").await;
    assert_eq!(
        std::fs::read_to_string(root.join("notes.txt")).unwrap(),
        "uncommitted work"
    );
    assert_eq!(
        std::fs::read_to_string(root.join("src/lib.rs")).unwrap(),
        "fn main() {}\n"
    );
    assert!(
        !root.join("scratch.txt").exists(),
        "files added after the checkpoint are gone"
    );
    assert_eq!(
        std::fs::read_to_string(root.join("target/build.log")).unwrap(),
        "rebuilt",
        "ignored files are left alone"
    );

    a.send("destroy", command(v1::WorkspaceAction::Destroy, "", None))
        .await;
    a.acked("destroy").await;
    assert!(!root.exists());
    a.send(
        "restore-again",
        command(v1::WorkspaceAction::Restore, &checkpoint, Some(spec)),
    )
    .await;
    a.acked("restore-again").await;
    assert_eq!(
        std::fs::read_to_string(root.join("notes.txt")).unwrap(),
        "uncommitted work"
    );
    assert_eq!(
        std::fs::read_to_string(root.join("src/lib.rs")).unwrap(),
        "fn main() {}\n"
    );

    let stored = a
        .remote(&w.origin)
        .get_checkpoint(&id, &checkpoint)
        .await
        .unwrap()
        .expect("the holder reads its checkpoint");
    assert_eq!(stored.kind(), v1::CheckpointKind::Manual);
    for (who, worker) in [
        ("another worker", &b),
        ("another organization's worker", &d),
    ] {
        let remote = worker.remote(&w.origin);
        assert_eq!(
            remote.get_checkpoint(&id, &checkpoint).await.unwrap(),
            None,
            "{who} cannot read the checkpoint"
        );
        for chunk in &stored.chunks {
            let hash = BlobHash::from_bytes(chunk).unwrap();
            assert_eq!(
                remote.get_chunk(hash, 1).await.unwrap(),
                None,
                "{who} cannot read its bundle"
            );
        }
        let answer = remote.put_checkpoint(&stored).await;
        assert!(
            matches!(
                answer,
                Ok(CopyAnswer::Stale) | Err(ApiError::Status { status: 404, .. })
            ),
            "{who} cannot store a checkpoint for the workspace: {answer:?}"
        );
    }
    let path = format!("{}{id}/checkpoints", paths::WORKSPACE_PREFIX);
    assert_eq!(
        w.status(Method::POST, &path, &d.token, stored.encode_to_vec())
            .await,
        StatusCode::NOT_FOUND
    );
    w.finish().await;
}

/// Retention (architecture section 11.7): five manifest versions are kept per session; a
/// session's bundle goes 30 days after its issue closed, and the chunks nothing references any
/// more leave the backend, while a freed chunk whose content a Drive file holds stays; the other
/// organization's copies are untouched.
#[tokio::test]
async fn stored_sessions_follow_the_retention_rules() {
    let Some(w) = world().await else {
        return;
    };
    let issue = w.issue(&w.alpha).await;
    let other_issue = w.issue(&w.bravo).await;
    let _ = other_issue;
    let a = w.worker(&w.alpha, 1).await;
    let d = w.worker(&w.bravo, 4).await;
    let run = w.place(&w.alpha, &a).await;
    let other_run = w.place(&w.bravo, &d).await;
    let stub = StubAdapter::new(stub_bin(), w.script.path().join("script.json"));

    let mut first_chunks = Vec::new();
    let target = Target {
        session_id: w.queued(run).session.session_id,
        run_id: run.0.to_string(),
        attempt: run.1,
    };
    let cx = stub_session(&a.root, "kept", 1);
    for version in 1..=7_u64 {
        let file = cx.account_home.dir.join("sessions/kept.jsonl");
        std::fs::write(&file, format!("{{\"version\":{version}}}\n")).unwrap();
        assert_eq!(
            sync::sync_session(&a.remote(&w.origin), &stub, &cx, &target)
                .await
                .unwrap(),
            Some(version)
        );
        if version == 1 {
            first_chunks = chunks_of(
                &a.remote(&w.origin)
                    .get_manifest(&target.session_id, &target.run_id, target.attempt)
                    .await
                    .unwrap()
                    .unwrap(),
            );
        }
    }
    let other_target = Target {
        session_id: w.queued(other_run).session.session_id,
        run_id: other_run.0.to_string(),
        attempt: other_run.1,
    };
    let other_cx = stub_session(&d.root, "theirs", 1);
    sync::sync_session(&d.remote(&w.origin), &stub, &other_cx, &other_target)
        .await
        .unwrap();
    let other_chunks = chunks_of(
        &d.remote(&w.origin)
            .get_manifest(
                &other_target.session_id,
                &other_target.run_id,
                other_target.attempt,
            )
            .await
            .unwrap()
            .unwrap(),
    );

    let first_text = "{\"version\":1}\n";
    let in_drive = BlobHash::digest(first_text.as_bytes());
    assert!(
        first_chunks.contains(&in_drive),
        "the first version is one chunk"
    );
    let (team, _) = w.scopes_of(&w.alpha, issue).await;
    w.drive_write(
        &w.alpha,
        json!({ "scope": "team", "scope_id": team, "path": "version.json", "text": first_text }),
    )
    .await;

    let later = time::OffsetDateTime::now_utc() + time::Duration::days(2);
    let policy = Retention::default();
    let report = w
        .sessions()
        .apply_retention(w.alpha.id, later, &policy)
        .await
        .expect("a chunk a Drive version holds does not stop the pass");
    assert!(
        report.objects_deleted >= 1,
        "the oldest version's chunks left the backend: {report:?}"
    );
    for hash in &first_chunks {
        assert_eq!(
            w.stored_object(&w.alpha, *hash).exists(),
            *hash == in_drive,
            "only the chunk a Drive file holds stays"
        );
    }
    let read = w
        .ok(
            &w.alpha,
            "drive.read",
            json!({ "scope": "team", "scope_id": team, "path": "version.json" }),
        )
        .await;
    assert_eq!(read["text"], first_text);
    let current = a
        .remote(&w.origin)
        .get_manifest(&target.session_id, &target.run_id, target.attempt)
        .await
        .unwrap()
        .expect("the current copy stays");
    assert_eq!(current.version, 7);

    w.end(&w.alpha, run).await;
    w.ok(
        &w.alpha,
        "issue.update",
        json!({ "issue": issue.to_string(), "status": "done" }),
    )
    .await;
    let soon = time::OffsetDateTime::now_utc() + time::Duration::days(29);
    w.sessions()
        .apply_retention(w.alpha.id, soon, &policy)
        .await
        .unwrap();
    for hash in chunks_of(&current) {
        assert!(
            w.stored_object(&w.alpha, hash).exists(),
            "within 30 days of closing the bundle stays"
        );
    }
    let past = time::OffsetDateTime::now_utc() + time::Duration::days(31);
    w.sessions()
        .apply_retention(w.alpha.id, past, &policy)
        .await
        .unwrap();
    for hash in chunks_of(&current) {
        assert!(
            !w.stored_object(&w.alpha, hash).exists(),
            "30 days after closing the bundle is gone"
        );
    }
    for hash in &other_chunks {
        assert!(
            w.stored_object(&w.bravo, *hash).exists(),
            "bravo's copy is untouched"
        );
    }
    w.finish().await;
}

/// A repository served over `file://` with partial clone allowed.
fn repository(at: &std::path::Path) -> String {
    let git = |args: &[&str]| {
        let output = std::process::Command::new("git")
            .args(args)
            .current_dir(at)
            .env("GIT_AUTHOR_NAME", "Test")
            .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
            .env("GIT_COMMITTER_NAME", "Test")
            .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
            .output()
            .unwrap();
        assert!(output.status.success(), "git {args:?}");
    };
    std::fs::create_dir_all(at.join("apps/web")).unwrap();
    std::fs::create_dir_all(at.join("docs")).unwrap();
    std::fs::write(at.join("apps/web/index.ts"), "web\n").unwrap();
    std::fs::write(at.join("docs/guide.md"), "guide\n").unwrap();
    git(&["init", "--quiet", "-b", "main"]);
    git(&["config", "uploadpack.allowFilter", "true"]);
    git(&["config", "uploadpack.allowAnySHA1InWant", "true"]);
    git(&["add", "--all"]);
    git(&["commit", "--quiet", "-m", "first"]);
    format!("file://{}", at.display())
}

/// US-22.4: a worker is lost after its run's checkpoint; the next run goes to another worker,
/// which holds only its own mirror, restores the blobless, sparse workspace from the platform and
/// carries on. What the first worker wrote after its last checkpoint is all that is lost. The
/// chain the second worker builds on the first one's checkpoint survives retention, and a
/// checkpoint cannot name a base that is not the workspace's.
#[tokio::test]
async fn us_22_4_a_lost_worker_loses_at_most_the_work_after_its_last_checkpoint() {
    let Some(w) = world().await else {
        return;
    };
    let source = tempfile::tempdir().unwrap();
    let url = repository(source.path());
    let repositories = vec![v1::RepositorySpec {
        url,
        path: "app".into(),
        fetch: v1::FetchShape::Blobless.into(),
        sparse_paths: vec!["apps/web".into()],
        ..Default::default()
    }];
    let issue = w.issue(&w.alpha).await;
    let mut a = w.worker(&w.alpha, 1).await;
    let mut b = w.worker(&w.alpha, 2).await;

    let first = w.place(&w.alpha, &a).await;
    let mut assign = w.assign(first, "lost-1");
    let workspace = assign.workspace.as_mut().unwrap();
    workspace.repositories.clone_from(&repositories);
    let id = workspace.workspace_id.clone();
    a.send("assign-1", platform_frame::Frame::Assign(assign))
        .await;
    let end = a.ended(&first.0.to_string()).await;
    assert_eq!(end.reason, "completed", "run one ended cleanly: {end:?}");
    let on_a = a.workspace(&id);
    assert_eq!(
        std::fs::read_to_string(on_a.join("app/apps/web/feature.txt")).unwrap(),
        "from run one\n"
    );
    std::fs::write(
        on_a.join("app/apps/web/lost.txt"),
        "after the last checkpoint\n",
    )
    .unwrap();
    w.end(&w.alpha, first).await;
    w.ok(
        &w.alpha,
        "comment.add",
        json!({ "issue": issue.to_string(), "body": "Carry on." }),
    )
    .await;

    let second = w.place(&w.alpha, &b).await;
    let mut assign = w.assign(second, "lost-2");
    let workspace = assign.workspace.as_mut().unwrap();
    assert!(
        !workspace.checkpoint_id.is_empty(),
        "the next run names the workspace's latest checkpoint"
    );
    let restored_from = workspace.checkpoint_id.clone();
    workspace.repositories.clone_from(&repositories);
    b.send("assign-2", platform_frame::Frame::Assign(assign))
        .await;
    let end = b.ended(&second.0.to_string()).await;
    assert_eq!(end.reason, "completed", "run two ended cleanly: {end:?}");
    let on_b = b.workspace(&id);
    assert_eq!(
        std::fs::read_to_string(on_b.join("app/apps/web/feature.txt")).unwrap(),
        "from run one\n"
    );
    assert_eq!(
        std::fs::read_to_string(on_b.join("notes.md")).unwrap(),
        "the workspace's own notes\n"
    );
    assert_eq!(
        std::fs::read_to_string(on_b.join("app/apps/web/more.txt")).unwrap(),
        "from run two\n"
    );
    assert!(
        !on_b.join("app/apps/web/lost.txt").exists(),
        "only the work after the last checkpoint is lost"
    );
    assert!(!on_b.join("app/docs").exists(), "the checkout stays sparse");
    let branch = std::process::Command::new("git")
        .args(["branch", "--show-current"])
        .current_dir(on_b.join("app"))
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&branch.stdout).trim(),
        format!("gremlet/{id}")
    );

    let remote_b = b.remote(&w.origin);
    let (_, latest) = w
        .sessions()
        .hold_workspace(w.alpha.id, issue, b.id)
        .await
        .unwrap();
    let latest = latest.unwrap().to_string();
    assert_ne!(latest, restored_from, "B stored its own checkpoint");
    let stored = remote_b
        .get_checkpoint(&id, &latest)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        stored.base_checkpoint_id, restored_from,
        "B built on A's checkpoint"
    );

    w.sessions()
        .apply_retention(
            w.alpha.id,
            time::OffsetDateTime::now_utc(),
            &Retention {
                run_end_checkpoints: time::Duration::ZERO,
                ..Retention::default()
            },
        )
        .await
        .unwrap();
    assert!(
        remote_b
            .get_checkpoint(&id, &restored_from)
            .await
            .unwrap()
            .is_some(),
        "retention keeps the checkpoint the latest builds on"
    );

    let mut forged = stored.clone();
    forged.base_checkpoint_id = CheckpointId::new().to_string();
    let answer = remote_b.put_checkpoint(&forged).await;
    assert!(
        matches!(answer, Err(ApiError::Status { status: 400, .. })),
        "a base that is not the workspace's is refused: {answer:?}"
    );
    let mut unknown = stored.clone();
    unknown.git_operation = "bisect".into();
    let answer = remote_b.put_checkpoint(&unknown).await;
    assert!(
        matches!(answer, Err(ApiError::Status { status: 400, .. })),
        "a git operation a move does not know is refused: {answer:?}"
    );
    w.finish().await;
}

/// WP-21: at a run's end the worker reports what the run changed in its checkout: the branch, its
/// base, the commit and push it made, and the files it left uncommitted. The platform keeps the
/// report, so a member reads it and each file's diff after the worker is gone; another
/// organization's member reads nothing, and only the worker that holds the workspace and the
/// run may report.
#[tokio::test]
async fn a_run_s_changes_are_kept_on_the_platform_and_read_without_the_worker() {
    let Some(w) = world().await else {
        return;
    };
    let source = tempfile::tempdir().unwrap();
    let url = repository(source.path());
    let issue = w.issue(&w.alpha).await;
    let mut a = w.worker(&w.alpha, 1).await;
    let b = w.worker(&w.alpha, 2).await;
    let d = w.worker(&w.bravo, 4).await;

    let project = w
        .ok(&w.alpha, "issue.get", json!({ "issue": issue.to_string() }))
        .await["project_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let registered = w
        .ok(
            &w.alpha,
            "project_repository.add",
            json!({ "project_id": project, "provider": "git", "remote_url": url,
                "default_branch": "main" }),
        )
        .await;
    let repository_id = registered["id"].as_str().unwrap().to_owned();

    let run = w.place(&w.alpha, &a).await;
    let mut assign = w.assign(run, "changes-1");
    let workspace = assign.workspace.as_mut().unwrap();
    workspace.repositories = vec![v1::RepositorySpec {
        repository_id: repository_id.clone(),
        url,
        base_ref: "main".into(),
        path: "app".into(),
        ..Default::default()
    }];
    let id = workspace.workspace_id.clone();
    a.send("assign", platform_frame::Frame::Assign(assign))
        .await;
    let end = a.ended(&run.0.to_string()).await;
    assert_eq!(end.reason, "completed", "{end:?}");
    let checkout = a.workspace(&id).join("app");
    let head = std::process::Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(&checkout)
        .output()
        .unwrap();
    let head = String::from_utf8_lossy(&head.stdout).trim().to_owned();
    let plan = std::fs::read_to_string(checkout.join("PLAN.md")).unwrap();
    let guide = std::fs::read_to_string(checkout.join("docs/guide.md")).unwrap();
    drop(a);

    let changes = w
        .ok(
            &w.alpha,
            "issue.changes",
            json!({ "issue": issue.to_string() }),
        )
        .await;
    assert_eq!(changes["run_id"], run.0.to_string(), "{changes}");
    assert_eq!(changes["workspace"], "held");
    let app = &changes["repositories"][0];
    assert_eq!(app["path"], "app");
    assert_eq!(app["branch"], format!("gremlet/{id}"));
    assert_eq!(app["base_ref"], "main");
    assert_eq!(app["head_sha"], head);
    assert_eq!(app["pushed_sha"], head, "the push is seen: {app}");
    assert_eq!(app["commits"][0]["subject"], "Extend the index");
    assert_eq!(app["commits"][0]["run_id"], run.0.to_string());
    assert_eq!(app["commits"].as_array().unwrap().len(), 1);
    let committed = &app["committed"][0];
    assert_eq!(committed["path"], "apps/web/index.ts");
    assert_eq!(committed["status"], "modified");
    assert_eq!(committed["additions"], 1);
    let uncommitted: Vec<(&str, &str)> = app["uncommitted"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| (f["path"].as_str().unwrap(), f["status"].as_str().unwrap()))
        .collect();
    assert_eq!(uncommitted.len(), 2, "{uncommitted:?}");
    assert!(
        uncommitted.contains(&("PLAN.md", "untracked")),
        "{uncommitted:?}"
    );
    assert!(
        uncommitted.contains(&("docs/guide.md", "modified")),
        "{uncommitted:?}"
    );
    assert_eq!(
        committed["document"],
        Value::Null,
        "a TypeScript file carries no texts"
    );
    let blobs = w.platform.blobs().unwrap();
    let text_of = async |hash: &Value| {
        let hash = hash.as_str().unwrap().parse().unwrap();
        let bytes = blobs.get(w.alpha.id, hash).await.unwrap().unwrap();
        String::from_utf8(bytes.to_vec()).unwrap()
    };
    let entry = |path: &str| {
        app["uncommitted"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["path"] == path)
            .unwrap()
            .clone()
    };
    let new_plan = entry("PLAN.md");
    assert_eq!(new_plan["document"]["before"], Value::Null, "{new_plan}");
    assert_eq!(text_of(&new_plan["document"]["after"]).await, plan);
    let edited = entry("docs/guide.md");
    assert_eq!(text_of(&edited["document"]["after"]).await, guide);
    assert_ne!(text_of(&edited["document"]["before"]).await, guide);

    let diff = w
        .ok(
            &w.alpha,
            "issue.change_diff",
            json!({ "issue": issue.to_string(), "repository_id": app["repository_id"],
                "scope": "uncommitted", "path": "PLAN.md" }),
        )
        .await;
    assert_eq!(diff["state"], "stored");
    assert!(diff["diff"].as_str().unwrap().contains("+# Plan"), "{diff}");
    // US-08.6: the branch the run pushed is the deliverable, and the ref and commit the platform
    // names for it are the ones the remote actually holds.
    let remote = |args: &[&str]| {
        let output = std::process::Command::new("git")
            .args(args)
            .current_dir(source.path())
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    };
    let branch = app["branch"].as_str().unwrap();
    let on_remote = remote(&["rev-parse", &format!("refs/heads/{branch}")]);
    assert_eq!(
        on_remote, app["pushed_sha"],
        "the remote holds the commit the run pushed: {app}"
    );
    let submitted = w
        .ok(
            &w.alpha,
            "deliverable.submit",
            json!({ "issue": issue.to_string(), "kind": "branch", "title": "The change",
                "repository_id": app["repository_id"], "branch": branch }),
        )
        .await;
    let read = w
        .ok(
            &w.alpha,
            "deliverable.get",
            json!({ "id": submitted["id"] }),
        )
        .await;
    assert_eq!(read["deliverable"]["content"], "ready", "{read}");
    assert_eq!(read["deliverable"]["branch"], branch, "{read}");
    assert_eq!(
        read["deliverable"]["head_sha"], on_remote,
        "the deliverable is the commit the remote holds: {read}"
    );

    let hidden = w
        .platform
        .call(
            w.bravo.principal.clone(),
            Via::Api,
            "issue.changes",
            json!({ "issue": issue.to_string() }),
        )
        .await
        .unwrap_err();
    assert_eq!(hidden.code, gremlet_core::ErrorCode::NotFound);

    let report = v1::WorkspaceChanges {
        run_id: run.0.to_string(),
        attempt: run.1,
        workspace_id: id.clone(),
        repositories: Vec::new(),
    };
    for (who, worker, status) in [
        ("another worker", &b, 412),
        ("another organization's worker", &d, 404),
    ] {
        let answer = worker.remote(&w.origin).put_changes(&report).await;
        assert!(
            matches!(answer, Err(ApiError::Status { status: got, .. }) if got == status),
            "{who} cannot report the run's changes: {answer:?}"
        );
    }
    w.finish().await;
}

/// US-25.4, the worker's side: a person ends a run while its worker is cut off. The platform
/// fences the attempt, and the worker that comes back is told so: it stops the attempt and stores
/// what it still held, including the work after its last checkpoint, as a separate leftover
/// checkpoint of that attempt. The leftover never becomes the workspace's latest checkpoint.
#[tokio::test]
async fn us_25_4_a_worker_that_returns_after_a_forced_end_keeps_its_leftover_apart() {
    let Some(w) = world().await else {
        return;
    };
    let source = tempfile::tempdir().unwrap();
    let url = repository(source.path());
    let issue = w.issue(&w.alpha).await;
    let mut a = w.worker(&w.alpha, 1).await;

    let first = w.place(&w.alpha, &a).await;
    let mut assign = w.assign(first, "lost-1");
    let workspace = assign.workspace.as_mut().unwrap();
    workspace.repositories = vec![v1::RepositorySpec {
        url,
        path: "app".into(),
        fetch: v1::FetchShape::Blobless.into(),
        sparse_paths: vec!["apps/web".into()],
        ..Default::default()
    }];
    let id = workspace.workspace_id.clone();
    a.supervisor.disconnected();
    a.send("assign-1", platform_frame::Frame::Assign(assign))
        .await;
    tokio::time::timeout(WAIT, a.supervisor.idle())
        .await
        .expect("the attempt ends on the worker, cut off from the platform");
    assert_eq!(
        a.supervisor.resumes().len(),
        1,
        "the worker still holds the attempt's end"
    );
    std::fs::write(
        a.workspace(&id).join("app/apps/web/lost.txt"),
        "after the last checkpoint\n",
    )
    .unwrap();

    let forced = w
        .ok(
            &w.alpha,
            "run.force_end",
            json!({ "run_id": first.0.to_string(), "note": "The worker is unreachable." }),
        )
        .await;
    assert_eq!(forced["run"]["state"], "ended");
    assert_eq!(forced["run"]["outcome"], "stopped");
    assert_eq!(forced["run"]["outcome_detail"], "forced");
    assert_eq!(
        forced["run"]["attempt"],
        first.1 + 1,
        "no placement holds the new number"
    );
    assert_eq!(forced["hold"]["reason"], "stopped");

    let answer = w
        .platform
        .reconcile_worker(
            &a.credential,
            &[gremlet_ops::runs::HeldAttempt {
                run_id: first.0.to_string(),
                attempt: first.1,
                last_seq: 0,
            }],
        )
        .await
        .unwrap();
    assert_eq!(
        answer.runs[0].action,
        gremlet_ops::runs::ReconcileAction::Fenced,
        "the old attempt is fenced"
    );
    a.rx = a.supervisor.connected(&v1::Welcome {
        connection_id: "worker-1-again".into(),
        runs: vec![v1::RunReconcile {
            run_id: first.0.to_string(),
            attempt: first.1,
            action: v1::RunReconcileAction::Fenced.into(),
            resume_from_seq: 0,
        }],
        ..Default::default()
    });

    let pool = w.test.database().pool().clone();
    let deadline = Instant::now() + WAIT;
    let (leftover, run_id, attempt): (uuid::Uuid, Option<uuid::Uuid>, Option<i32>) = loop {
        let found = sqlx::query_as(
            "SELECT id, run_id, attempt FROM workspace_checkpoint WHERE kind = 'leftover'",
        )
        .fetch_optional(&pool)
        .await
        .unwrap();
        if let Some(found) = found {
            break found;
        }
        assert!(Instant::now() < deadline, "the leftover checkpoint arrives");
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    assert_eq!(run_id, Some(first.0.uuid()));
    assert_eq!(attempt, Some(i32::try_from(first.1).unwrap()));
    let (_, latest) = w
        .sessions()
        .hold_workspace(w.alpha.id, issue, a.id)
        .await
        .unwrap();
    assert_ne!(
        latest.map(|id| id.uuid()),
        Some(leftover),
        "the leftover is kept apart from the workspace's latest checkpoint"
    );

    let session = w
        .ok(
            &w.alpha,
            "issue.session",
            json!({ "issue": issue.to_string() }),
        )
        .await;
    let offered = &session["leftovers"][0];
    assert_eq!(
        offered["id"],
        CheckpointId::from_uuid(leftover).to_string(),
        "the issue offers the leftover: {session}"
    );
    assert_eq!(offered["worker_id"], a.id.to_string());
    assert_eq!(offered["run_id"], first.0.to_string());
    assert_eq!(offered["attempt"], first.1);
    assert!(offered["created_at"].is_string());
    let taken = w
        .ok(
            &w.alpha,
            "issue.take_leftover",
            json!({ "issue": issue.to_string(), "checkpoint": offered["id"] }),
        )
        .await;
    assert_eq!(taken["restored_on"], a.id.to_string());
    let (_, latest) = w
        .sessions()
        .hold_workspace(w.alpha.id, issue, a.id)
        .await
        .unwrap();
    assert_eq!(
        latest.map(|id| id.to_string()).as_deref(),
        taken["latest_checkpoint_id"].as_str(),
        "the next run starts from what the worker still held"
    );
    w.finish().await;
}

/// The assignment's Drives as the gateway encodes them into the Assign frame.
fn drives_of(queued: &AssignCommand) -> Vec<v1::DriveSnapshot> {
    queued
        .drives
        .iter()
        .map(|drive| v1::DriveSnapshot {
            scope: drive.scope.clone(),
            drive_id: drive.drive_id.clone(),
            writable: drive.writable,
            left_out: drive.left_out,
            files: drive
                .files
                .iter()
                .map(|file| v1::DriveEntry {
                    path: file.path.clone(),
                    version: file.version,
                    sha256: file.sha256.parse::<BlobHash>().unwrap().as_bytes().to_vec(),
                    size: file.size,
                    other_team: file.other_team,
                })
                .collect(),
        })
        .collect()
}

impl World {
    /// The issue's team and project, as Drive scope ids.
    async fn scopes_of(&self, org: &TestOrganization, issue: IssueId) -> (String, String) {
        let issue = self
            .ok(org, "issue.get", json!({ "issue": issue.to_string() }))
            .await;
        let field = |name: &str| issue[name].as_str().unwrap().to_owned();
        (field("assignee_team_id"), field("project_id"))
    }

    async fn drive_write(&self, org: &TestOrganization, input: Value) -> Value {
        self.ok(org, "drive.write", input).await
    }

    async fn transcript_event(&self, org: &TestOrganization, issue: IssueId, kind: &str) -> Value {
        let page = self
            .ok(
                org,
                "issue.transcript",
                json!({ "issue": issue.to_string(), "limit": 1000 }),
            )
            .await;
        page["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["kind"] == kind)
            .cloned()
            .unwrap_or_else(|| panic!("a {kind} event: {page}"))
    }
}

/// DRV-1, Appendix A: the run's lead finds the organization's, the project's, and the team's
/// Drives under drive/ and is told where they are; what it writes and changes in its team's
/// Drive and deletes in its project's becomes versions by the run, while what it wrote into the
/// organization's Drive and a reserved folder is refused and noted in the run's transcript.
#[tokio::test]
async fn a_run_s_lead_works_in_the_drives_and_its_changes_are_written_back() {
    let Some(w) = world().await else {
        return;
    };
    let issue = w.issue(&w.alpha).await;
    let (team, project) = w.scopes_of(&w.alpha, issue).await;
    w.drive_write(
        &w.alpha,
        json!({ "scope": "organization", "path": "handbook.md", "text": "Be kind." }),
    )
    .await;
    w.drive_write(
        &w.alpha,
        json!({ "scope": "team", "scope_id": team, "path": "plan.md", "text": "Step one." }),
    )
    .await;
    w.drive_write(
        &w.alpha,
        json!({ "scope": "project", "scope_id": project, "path": "old.md", "text": "Old." }),
    )
    .await;
    w.drive_write(
        &w.alpha,
        json!({ "scope": "member", "path": "prefs.md", "text": "Short." }),
    )
    .await;
    w.drive_write(
        &w.alpha,
        json!({ "scope": "team", "scope_id": team, "path": "big.txt",
            "text": "x".repeat(MAX_WORKER_BLOB_BYTES + 1) }),
    )
    .await;
    let reviewers = w
        .ok(
            &w.alpha,
            "team.create",
            json!({ "project_id": project, "name": "Reviewers", "harness": "codex",
                "lead": { "name": "Reviewer" } }),
        )
        .await;
    sqlx::query(
        "UPDATE drive_file_version v SET content_team_id = $1 FROM drive_file f \
         WHERE f.id = v.file_id AND f.path = 'old.md'",
    )
    .bind(
        reviewers["id"]
            .as_str()
            .unwrap()
            .parse::<TeamId>()
            .unwrap()
            .uuid(),
    )
    .execute(w.test.database().pool())
    .await
    .unwrap();
    let mut a = w.worker(&w.alpha, 1).await;

    let run = w.place(&w.alpha, &a).await;
    let queued = w.queued(run);
    let in_team: Vec<(&str, u32)> = queued
        .drives
        .iter()
        .filter(|d| d.scope == "team")
        .map(|d| (d.files[0].path.as_str(), d.left_out))
        .collect();
    assert_eq!(
        in_team,
        [("plan.md", 1)],
        "a file above the worker's blob limit stays out of the assignment and is counted"
    );
    let other_team: Vec<&str> = queued
        .drives
        .iter()
        .flat_map(|d| d.files.iter())
        .filter(|f| f.other_team)
        .map(|f| f.path.as_str())
        .collect();
    assert_eq!(
        other_team,
        ["old.md"],
        "a file whose content another team wrote is marked as such"
    );
    let mut assign = w.assign(run, "drive-1");
    assign.drives = drives_of(&queued);
    let id = assign.workspace.as_ref().unwrap().workspace_id.clone();
    a.send("assign", platform_frame::Frame::Assign(assign))
        .await;
    let end = a.ended(&run.0.to_string()).await;
    assert_eq!(end.reason, "completed", "{end:?}");
    let said = a.messages(&run.0.to_string());
    let notes = said.last().unwrap();
    assert!(notes.contains("# Drives"), "{notes}");
    assert!(
        notes.contains("`drive/team/`: this team's own Drive, writable"),
        "{notes}"
    );
    assert!(!notes.contains("drive/member"), "{notes}");
    assert!(
        notes.contains("Another team wrote the content of these files")
            && notes.contains("drive/project/old.md`"),
        "{notes}"
    );
    assert!(
        notes.contains("1 of its files are not copied here"),
        "{notes}"
    );
    assert_eq!(
        std::fs::read_to_string(a.workspace(&id).join("drive/team/notes/new.md")).unwrap(),
        "New notes."
    );

    let plan = w
        .ok(
            &w.alpha,
            "drive.history",
            json!({ "scope": "team", "scope_id": team, "path": "plan.md" }),
        )
        .await;
    let version = &plan["versions"][0];
    assert_eq!(version["version"], 2, "{plan}");
    assert_eq!(version["replaced_version"], Value::Null);
    assert_eq!(version["written_by"]["run_id"], run.0.to_string());
    assert_eq!(version["written_by"]["team_id"], team.as_str());
    let read = w
        .ok(
            &w.alpha,
            "drive.read",
            json!({ "scope": "team", "scope_id": team, "path": "notes/new.md" }),
        )
        .await;
    assert_eq!(read["text"], "New notes.");
    let old = w
        .platform
        .call(
            w.alpha.principal.clone(),
            Via::Api,
            "drive.read",
            json!({ "scope": "project", "scope_id": project, "path": "old.md" }),
        )
        .await
        .unwrap_err();
    assert_eq!(
        old.code,
        gremlet_core::ErrorCode::NotFound,
        "the run deleted it"
    );
    let listed = w
        .ok(&w.alpha, "drive.list", json!({ "scope": "organization" }))
        .await;
    assert_eq!(listed["files"].as_array().unwrap().len(), 1, "{listed}");

    let synced = w.transcript_event(&w.alpha, issue, "drive.synced").await;
    let refused: Vec<(&str, &str)> = synced["payload"]["refused"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| (r["path"].as_str().unwrap(), r["reason"].as_str().unwrap()))
        .collect();
    assert_eq!(refused.len(), 2, "{synced}");
    assert!(
        refused
            .iter()
            .any(|(p, r)| *p == "sneaky.md" && r.starts_with("drive_read_only")),
        "{refused:?}"
    );
    assert!(
        refused
            .iter()
            .any(|(p, r)| *p == "rules/deploy.md" && r.starts_with("reserved_path")),
        "{refused:?}"
    );
    assert_eq!(
        synced["payload"]["deleted"],
        json!([{ "scope": "project", "path": "old.md" }])
    );
    w.finish().await;
}

/// 228-H3: the run's lead writes 14 files of 8,000,000 bytes into its team's Drive, past the
/// write-back's 100 MiB at the 14th. The worker reports that file by its size alone, without a
/// hash; the gateway takes the report, the platform refuses that file as over_limit, and the 13
/// within the limits are written as versions. The default write limits (500 per run) allow them.
/// Hashing, encrypting, and storing 104 MB takes a debug build about 35 seconds, so the end of
/// the run gets two minutes.
#[tokio::test]
async fn a_write_back_past_its_limits_writes_the_files_within_them_and_refuses_the_rest() {
    let Some(w) = world().await else {
        return;
    };
    let issue = w.issue(&w.alpha).await;
    let (team, _) = w.scopes_of(&w.alpha, issue).await;
    w.drive_write(
        &w.alpha,
        json!({ "scope": "team", "scope_id": team, "path": "plan.md", "text": "Step one." }),
    )
    .await;
    let mut a = w.worker(&w.alpha, 1).await;
    a.wait = Duration::from_secs(120);
    let run = w.place(&w.alpha, &a).await;
    let queued = w.queued(run);
    let mut assign = w.assign(run, "drive-3");
    assign.drives = drives_of(&queued);
    a.send("assign", platform_frame::Frame::Assign(assign))
        .await;
    let end = a.ended(&run.0.to_string()).await;
    assert_eq!(end.reason, "completed", "{end:?}");

    let synced = w.transcript_event(&w.alpha, issue, "drive.synced").await;
    let mut written: Vec<&str> = synced["payload"]["written"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["path"].as_str().unwrap())
        .collect();
    written.sort_unstable();
    let within: Vec<String> = (1..=13).map(|i| format!("big{i:02}.bin")).collect();
    assert_eq!(written, within, "{synced}");
    let refused: Vec<(&str, &str)> = synced["payload"]["refused"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| (r["path"].as_str().unwrap(), r["reason"].as_str().unwrap()))
        .collect();
    assert_eq!(refused.len(), 1, "{synced}");
    assert_eq!(refused[0].0, "big14.bin");
    assert!(refused[0].1.starts_with("over_limit"), "{refused:?}");
    let last = w
        .ok(
            &w.alpha,
            "drive.history",
            json!({ "scope": "team", "scope_id": team, "path": "big13.bin" }),
        )
        .await;
    assert_eq!(
        last["versions"][0]["written_by"]["run_id"],
        run.0.to_string()
    );
    w.finish().await;
}

/// D3: a person writes the file the run is changing between the workspace's prepare and the
/// run's end. The run's version still becomes current, names the person's version as the one
/// it replaced, and the run's transcript says so.
#[tokio::test]
async fn a_file_a_person_changed_during_the_run_is_replaced_and_the_run_says_so() {
    let Some(w) = world().await else {
        return;
    };
    let issue = w.issue(&w.alpha).await;
    let (team, _) = w.scopes_of(&w.alpha, issue).await;
    let plan = json!({ "scope": "team", "scope_id": team, "path": "plan.md" });
    let mut write = plan.clone();
    write["text"] = json!("Step one.");
    w.drive_write(&w.alpha, write).await;
    let mut a = w.worker(&w.alpha, 1).await;

    let run = w.place(&w.alpha, &a).await;
    let mut assign = w.assign(run, "drive-2");
    assign.drives = drives_of(&w.queued(run));
    let id = assign.workspace.as_ref().unwrap().workspace_id.clone();
    a.send("assign", platform_frame::Frame::Assign(assign))
        .await;
    let copy = a.workspace(&id).join("drive/team/plan.md");
    let deadline = Instant::now() + WAIT;
    while std::fs::read_to_string(&copy).ok().as_deref() != Some("Step one.") {
        assert!(
            Instant::now() < deadline,
            "the workspace was prepared with the plan"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let mut person = plan.clone();
    person["text"] = json!("A person's step two.");
    w.drive_write(&w.alpha, person).await;
    std::fs::write(a.workspace(&id).join("go"), "").unwrap();
    let end = a.ended(&run.0.to_string()).await;
    assert_eq!(end.reason, "completed", "{end:?}");

    let history = w.ok(&w.alpha, "drive.history", plan.clone()).await;
    assert_eq!(history["versions"][0]["version"], 3, "{history}");
    assert_eq!(history["versions"][0]["replaced_version"], 2);
    assert_eq!(history["versions"][1]["written_by"]["run_id"], Value::Null);
    let read = w.ok(&w.alpha, "drive.read", plan.clone()).await;
    assert_eq!(read["text"], "The run.");
    let synced = w.transcript_event(&w.alpha, issue, "drive.synced").await;
    assert_eq!(
        synced["payload"]["written"],
        json!([{ "scope": "team", "path": "plan.md", "version": 3, "replaced_version": 2 }])
    );
    assert!(
        synced["payload"]["text"]
            .as_str()
            .unwrap()
            .contains("version 3 replaced version 2"),
        "{synced}"
    );
    w.finish().await;
}

/// The member's Drive (threat model T3): no worker, a shared one or the responsible member's own
/// personal one, gets a member Drive in its assignment or can download a member Drive file, while
/// it can download the organization's.
#[tokio::test]
async fn no_worker_gets_the_member_s_drive() {
    let Some(w) = world().await else {
        return;
    };
    let issue = w.issue(&w.alpha).await;
    w.drive_write(
        &w.alpha,
        json!({ "scope": "organization", "path": "handbook.md", "text": "Be kind." }),
    )
    .await;
    w.drive_write(
        &w.alpha,
        json!({ "scope": "member", "path": "prefs.md", "text": "Short answers." }),
    )
    .await;
    let prefs = BlobHash::digest(b"Short answers.");
    let handbook = BlobHash::digest(b"Be kind.");
    let mut shared = w.worker(&w.alpha, 1).await;
    let personal = w.worker(&w.alpha, 2).await;
    let mut tenant = w
        .test
        .database()
        .begin_tenant(w.alpha.id.uuid())
        .await
        .unwrap();
    sqlx::query("UPDATE worker SET owner_member_id = $1 WHERE id = $2")
        .bind(w.alpha.principal.member_id().uuid())
        .bind(personal.id.uuid())
        .execute(tenant.connection())
        .await
        .unwrap();
    tenant.commit().await.unwrap();

    let first = w.place(&w.alpha, &shared).await;
    let queued = w.queued(first);
    let scopes: Vec<&str> = queued.drives.iter().map(|d| d.scope.as_str()).collect();
    assert_eq!(scopes, ["organization", "project", "team"]);
    let remote = shared.remote(&w.origin);
    assert!(
        remote.get_chunk(handbook, 8).await.unwrap().is_some(),
        "the organization's Drive is readable"
    );
    assert!(
        remote.get_chunk(prefs, 14).await.unwrap_or(None).is_none(),
        "a shared worker cannot download the member's Drive"
    );
    assert!(!remote.has_chunk(prefs).await.unwrap());
    let mut assign = w.assign(first, "first");
    assign.drives = drives_of(&queued);
    shared
        .send("assign-1", platform_frame::Frame::Assign(assign))
        .await;
    shared.ended(&first.0.to_string()).await;
    w.end(&w.alpha, first).await;
    w.ok(
        &w.alpha,
        "comment.add",
        json!({ "issue": issue.to_string(), "body": "Again." }),
    )
    .await;

    let second = w.place(&w.alpha, &personal).await;
    let queued = w.queued(second);
    let scopes: Vec<&str> = queued.drives.iter().map(|d| d.scope.as_str()).collect();
    assert_eq!(
        scopes,
        ["organization", "project", "team"],
        "not even the member's own worker gets the member's Drive"
    );
    let remote = personal.remote(&w.origin);
    assert!(remote.get_chunk(handbook, 8).await.unwrap().is_some());
    assert!(
        remote.get_chunk(prefs, 14).await.unwrap_or(None).is_none(),
        "the member's own worker cannot download it either"
    );
    w.finish().await;
}

/// More than four runs of one worker that end at once write back every file: the worker's
/// uploads past its slots are answered busy, and it tries them again until they are taken, here
/// while four of its uploads wait for content held past the bound on a lock wait.
#[tokio::test]
async fn more_than_four_runs_of_one_worker_ending_at_once_write_back_every_file() {
    const RUNS: usize = 6;
    const FILES: usize = 3;
    let Some(w) = world().await else {
        return;
    };
    let project = w
        .ok(
            &w.alpha,
            "project.create",
            json!({ "name": "Core", "key": "CORE" }),
        )
        .await;
    w.ok(
        &w.alpha,
        "organization_key.set",
        json!({ "harness": "codex", "api_key": "sk-test-not-a-real-key" }),
    )
    .await;
    for n in 0..RUNS {
        let team = w
            .ok(
                &w.alpha,
                "team.create",
                json!({ "project_id": project["id"], "name": format!("Builders {n}"),
                    "harness": "codex", "lead": { "name": "Lead" } }),
            )
            .await;
        w.ok(
            &w.alpha,
            "issue.create",
            json!({ "title": format!("Write back {n}"), "assignee_team_id": team["id"],
                "project_id": project["id"] }),
        )
        .await;
    }
    let worker = w.worker(&w.alpha, 1).await;
    sqlx::query("UPDATE worker SET max_attempts = $2 WHERE id = $1")
        .bind(worker.id.uuid())
        .bind(RUNS as i32)
        .execute(w.test.database().pool())
        .await
        .unwrap();
    *w.pick.0.lock().unwrap() = worker.id;
    w.platform
        .orchestrate(w.alpha.id, &w.pick, w.platform.runs())
        .await
        .unwrap();
    let runs: Vec<(String, u32)> = w
        .platform
        .runs()
        .outbox(&worker.credential)
        .await
        .unwrap()
        .into_iter()
        .filter_map(|outgoing| match outgoing.command {
            Command::Assign(assign) => Some((assign.run_id, assign.attempt)),
            _ => None,
        })
        .collect();
    assert_eq!(runs.len(), RUNS, "every run is on the one worker");
    let content = |run: usize, file: usize| format!("run {run}, file {file}").into_bytes();

    let mut held = w
        .test
        .database()
        .begin_tenant(w.alpha.id.uuid())
        .await
        .unwrap();
    for run in 0..4 {
        held.lock_blob_hash(BlobHash::digest(&content(run, 0)))
            .await
            .unwrap();
    }
    let ends: Vec<_> = runs
        .iter()
        .cloned()
        .enumerate()
        .map(|(n, (run_id, attempt))| {
            let remote = worker.remote(&w.origin);
            tokio::spawn(async move {
                let mut report = v1::DriveChanges {
                    run_id: run_id.clone(),
                    attempt,
                    ..Default::default()
                };
                for file in 0..FILES {
                    let bytes = content(n, file);
                    let hash = BlobHash::digest(&bytes);
                    remote
                        .put_drive_content(&run_id, attempt, hash, &bytes)
                        .await
                        .unwrap();
                    report.changes.push(v1::DriveChange {
                        scope: "team".into(),
                        path: format!("file-{file}.md"),
                        sha256: hash.as_bytes().to_vec(),
                        size: bytes.len() as u64,
                        ..Default::default()
                    });
                }
                remote.put_drive_changes(&report).await.unwrap()
            })
        })
        .collect();
    tokio::time::sleep(gremlet_ops::UPLOAD_LOCK_WAIT + Duration::from_secs(1)).await;
    held.commit().await.unwrap();
    for end in ends {
        let result = end.await.unwrap();
        assert_eq!(result.outcomes.len(), FILES);
        for outcome in result.outcomes {
            assert!(
                outcome.refused.is_empty(),
                "{}: {}",
                outcome.path,
                outcome.refused
            );
            assert_eq!(outcome.version, 1, "{}", outcome.path);
        }
    }
    w.finish().await;
}
