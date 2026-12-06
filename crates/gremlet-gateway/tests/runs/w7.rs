use super::*;

const CONE: &str = "projects/0000";

struct Sample<'a> {
    platform: &'a Platform,
    org: &'a TestOrganization,
    worker: &'a RealWorker,
    fixture: &'a Path,
}

impl Sample<'_> {
    async fn call(&self, name: &str, input: Value) -> Value {
        call(self.platform, self.org, name, input).await
    }

    async fn project(&self, key: &str, mode: &str, limit: u32) -> Value {
        let project = self.call("project.create", json!({
            "name": key, "key": key, "repository": {
                "provider": "git", "remote_url": format!("file://{}", self.fixture.display()),
                "default_branch": "main"
            }
        })).await["id"].clone();
        self.policy(&project, self.worker.id, mode, limit).await;
        project
    }

    /// The workspace policy of the project on one worker: a blobless fetch of the sparse cone,
    /// as many workspaces as the sample needs at once.
    async fn policy(&self, project: &Value, worker: WorkerId, mode: &str, limit: u32) {
        self.call(
            "workspace_policy.set",
            json!({
                "project_id": project, "worker_id": worker, "mode": mode,
                "fetch": "blobless", "sparse_paths": [CONE], "max_workspaces": limit
            }),
        )
        .await;
    }

    async fn team(&self, project: &Value, name: &str) -> Value {
        self.team_on(project, name, None).await
    }

    /// A team whose work starts on `worker` when given, or wherever placement finds it.
    async fn team_on(&self, project: &Value, name: &str, worker: Option<WorkerId>) -> Value {
        self.call(
            "team.create",
            json!({
                "project_id": project, "name": name, "harness": "codex", "repo_access": "write",
                "target_worker_id": worker.map(|id| id.to_string()),
                "lead": {"name": name, "model": "stub-lead"}
            }),
        )
        .await["id"]
            .clone()
    }

    async fn issue(&self, project: &Value, team: &Value, title: &str) -> String {
        self.call(
            "issue.create",
            json!({
                "project_id": project, "assignee_team_id": team, "title": title
            }),
        )
        .await["id"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    async fn schedule(&self) {
        self.platform
            .orchestrate(self.org.id, &On(self.worker.id), self.platform.runs())
            .await
            .unwrap();
    }

    /// One orchestration pass wherever placement finds the team's target, so a run of a team
    /// that moved goes where it moved to.
    async fn pass(&self) {
        self.platform
            .orchestrate(self.org.id, &AnyOnlineWorker, self.platform.runs())
            .await
            .unwrap();
    }

    /// The issue's newest run, with its attempts.
    async fn run_on(&self, issue: &str) -> Value {
        self.call("run.list", json!({ "issue": issue })).await["items"][0].clone()
    }

    async fn relocation(&self, id: &Value) -> Value {
        self.call("relocation.get", json!({ "relocation_id": id }))
            .await
    }

    /// Waits until each worker is recorded online, as placement sees it.
    async fn online(&self, workers: &[WorkerId]) {
        wait("the workers to be online", || async {
            let inventory = self.call("worker.list", json!({})).await;
            let items = inventory["items"].as_array().unwrap();
            workers
                .iter()
                .all(|id| {
                    items
                        .iter()
                        .any(|row| row["id"] == id.to_string() && row["status"] == "online")
                })
                .then_some(())
        })
        .await;
    }

    async fn ended(&self, issue: &str) {
        wait("a stub run to end", || async {
            let run = run_of(self.platform, self.org, issue).await;
            if run["state"] != "ended" {
                return None;
            }
            assert_eq!(run["outcome"], "finished", "{run}");
            Some(())
        })
        .await;
    }

    async fn ready(&self, issue: &str, schedule: bool, reports: usize) {
        wait("the stub to report workspace readiness", || async {
            if schedule {
                self.schedule().await;
            }
            let page = self.call("issue.transcript", json!({"issue": issue})).await;
            (page["items"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|event| {
                    event["kind"] == "message" && event["payload"]["text"] == "w7-ready"
                })
                .count()
                >= reports)
                .then_some(())
        })
        .await;
    }

    fn checkout(&self, workspace: &str) -> Option<PathBuf> {
        let root = self.worker.dir.path().join("runs/ws");
        let workspace = if workspace == "shared" {
            std::fs::read_dir(&root)
                .ok()?
                .flatten()
                .find(|e| e.file_name().to_string_lossy().starts_with("shared-"))?
                .path()
        } else {
            root.join(workspace)
        };
        std::fs::read_dir(workspace)
            .ok()?
            .flatten()
            .map(|entry| entry.path())
            .find(|path| path.join(".git").exists())
    }

    fn promised(&self) -> usize {
        let repos = self.worker.dir.path().join("runs/repos");
        let mirrors: Vec<_> = std::fs::read_dir(repos)
            .unwrap()
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.join("objects").is_dir())
            .collect();
        assert_eq!(
            mirrors.len(),
            1,
            "the project modes share one blobless mirror"
        );
        git(
            &mirrors[0],
            &["rev-list", "--objects", "--all", "--missing=print"],
        )
        .lines()
        .filter(|line| line.starts_with('?'))
        .count()
    }

    async fn checkpoint(
        &self,
        issue: &str,
        command: &str,
    ) -> (gremlet_core::id::CheckpointId, u64) {
        let action = platform_frame::Frame::WorkspaceCommand(v1::WorkspaceCommand {
            workspace_id: issue.to_owned(),
            action: v1::WorkspaceAction::Checkpoint.into(),
            ..Default::default()
        });
        assert!(self.worker.supervisor.handle(command, action).await);
        let sessions = self.platform.sessions().unwrap();
        let issue = issue.parse().unwrap();
        let (_, id) = sessions
            .hold_workspace(self.org.id, issue, self.worker.id)
            .await
            .unwrap();
        let id = id.expect("the manual checkpoint reached the platform");
        let worker = self
            .platform
            .worker_store()
            .credential(self.worker.id)
            .await
            .unwrap()
            .unwrap();
        let stored = sessions.checkpoint(&worker, issue, id).await.unwrap();
        (id, stored.checkpoint.size)
    }
}

async fn wait<T, F, Fut>(what: &str, mut check: F) -> T
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Option<T>>,
{
    tokio::time::timeout(Duration::from_secs(180), async {
        loop {
            if let Some(value) = check().await {
                break value;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("timed out waiting for {what}"))
}

fn edit(checkout: &Path) {
    for index in 0..10 {
        std::fs::write(
            checkout.join(format!("{CONE}/src/file-{index:04}.txt")),
            "edited\n",
        )
        .unwrap();
        std::fs::write(
            checkout.join(format!("{CONE}/scratch-{index}.txt")),
            "untracked\n",
        )
        .unwrap();
    }
}

fn verify_edits(mut read: impl FnMut(&str) -> String) {
    for index in 0..10 {
        assert_eq!(
            read(&format!("{CONE}/src/file-{index:04}.txt")).trim_end(),
            "edited"
        );
        assert_eq!(
            read(&format!("{CONE}/scratch-{index}.txt")).trim_end(),
            "untracked"
        );
    }
}

async fn measure(test: TestPlatform, fixture: &Path) -> Value {
    let platform = &test.platform;
    let org = test.organization("w7", "WSE").await;
    call(
        platform,
        &org,
        "organization_key.set",
        json!({
            "harness": "codex", "api_key": "sk-test-not-a-real-key"
        }),
    )
    .await;
    let addr = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .unwrap()
        .local_addr()
        .unwrap();
    let served = serve_gateway(platform, addr, true).await;
    let worker =
        real_worker_with_sessions(platform, &org, &format!("http://{addr}"), true, SCRIPT).await;
    let sample = Sample {
        platform,
        org: &org,
        worker: &worker,
        fixture,
    };
    wait("the worker to be online", || async {
        let inventory = sample.call("worker.list", json!({})).await;
        inventory["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["id"] == worker.id.to_string() && row["status"] == "online")
            .then_some(())
    })
    .await;

    let shared = sample.project("SHARE", "shared", 2).await;
    let first_team = sample.team(&shared, "First").await;
    let second_team = sample.team(&shared, "Second").await;
    let first = sample.issue(&shared, &first_team, "W7 hold").await;
    sample.schedule().await;
    let shared_dir = wait("the first lease holder's stub", || async {
        sample
            .checkout("shared")
            .filter(|path| path.join(".w7-ready").is_file())
    })
    .await;
    let second = sample.issue(&shared, &second_team, "W7 inspect").await;
    sample.schedule().await;
    let blocked = run_of(platform, &org, &second).await;
    assert_eq!(blocked["blocked_reason"], "checkout_busy");
    assert_eq!(blocked["blocked_by_issue_id"], first);
    edit(&shared_dir);
    let initial = sample.promised();
    assert!(initial > 0);
    std::fs::write(shared_dir.join(".w7-release"), "").unwrap();
    sample.ended(&first).await;
    let start = Instant::now();
    sample.ready(&second, true, 1).await;
    let hand_over = start.elapsed().as_secs_f64();
    sample.ended(&second).await;
    assert_eq!(
        git(&shared_dir, &["branch", "--show-current"]),
        format!("gremlet/{second}")
    );
    verify_edits(|path| {
        git(
            &shared_dir,
            &["show", &format!("refs/gremlet/parked/{first}/0:{path}")],
        )
    });
    assert!(!shared_dir.join(format!("{CONE}/scratch-0.txt")).exists());
    assert!(!shared_dir.join("projects/0001").exists());
    let after_hand_over = sample.promised();
    assert_eq!(after_hand_over, initial);

    let plain = sample.project("PLAIN", "worktree", 1).await;
    let team = sample.team(&plain, "Worktrees").await;
    let original = sample.issue(&plain, &team, "W7 inspect").await;
    let start = Instant::now();
    sample.ready(&original, true, 1).await;
    let warm_ready = start.elapsed().as_secs_f64();
    sample.ended(&original).await;
    let checkout = sample.checkout(&original).unwrap();
    assert!(!checkout.join("projects/0001").exists());
    std::fs::write(checkout.join("w7-baseline.txt"), "baseline\n").unwrap();
    let (baseline, _) = sample.checkpoint(&original, "w7-baseline").await;
    let before_checkpoint = sample.promised();
    edit(&checkout);
    let start = Instant::now();
    let (checkpoint, bytes) = sample.checkpoint(&original, "w7-incremental").await;
    let incremental = start.elapsed().as_secs_f64();
    assert_ne!(checkpoint, baseline);
    assert!(
        bytes > 0 && bytes < 64 * 1024,
        "incremental bundle contains only the edits"
    );
    let after_checkpoint = sample.promised();
    assert_eq!(after_checkpoint, before_checkpoint);

    let replacement = sample.issue(&plain, &team, "W7 inspect replacement").await;
    let start = Instant::now();
    sample.schedule().await;
    wait("the original worktree to be parked", || async {
        (!checkout.exists()).then_some(())
    })
    .await;
    let parking = start.elapsed().as_secs_f64();
    sample.ready(&replacement, false, 1).await;
    let replacement_ready = start.elapsed().as_secs_f64();
    sample.ended(&replacement).await;
    let after_parking = sample.promised();
    assert_eq!(after_parking, before_checkpoint);

    sample
        .call(
            "comment.add",
            json!({"issue": original, "body": "W7 inspect restored"}),
        )
        .await;
    let start = Instant::now();
    sample.schedule().await;
    sample.ready(&original, false, 2).await;
    let restore = start.elapsed().as_secs_f64();
    sample.ended(&original).await;
    let restored = sample
        .checkout(&original)
        .expect("the original worktree is restored");
    verify_edits(|path| std::fs::read_to_string(restored.join(path)).unwrap());
    assert!(!restored.join("projects/0001").exists());
    let after_restore = sample.promised();
    assert_eq!(after_restore, before_checkpoint);
    let result = json!({
        "warm_ready_s": warm_ready, "incremental_checkpoint_s": incremental, "checkpoint_bytes": bytes,
        "hand_over_s": hand_over, "parking_s": parking, "replacement_ready_s": replacement_ready,
        "parked_restore_s": restore, "promised_before_hand_over": initial,
        "promised_after_hand_over": after_hand_over, "promised_before_checkpoint": before_checkpoint,
        "promised_after_checkpoint": after_checkpoint, "promised_after_parking": after_parking,
        "promised_after_restore": after_restore
    });
    drop(worker);
    served.stop().await;
    test.drop().await;
    result
}

#[tokio::test(flavor = "multi_thread")]
async fn us_19_1_workspace_phases_with_a_real_worker_and_stub_harness() {
    let full = std::env::var_os("GREMLET_W7_FIXTURE").map(PathBuf::from);
    let Some(test) = TestPlatform::new().await else {
        assert!(full.is_none(), "W7 measurements require Postgres");
        return;
    };
    let scratch = tempfile::tempdir().unwrap();
    let fixture = fixture(full.as_deref(), scratch.path());
    let samples = if full.is_some() { 3 } else { 1 };
    let mut test = Some(test);
    for index in 1..=samples {
        if test.is_none() {
            test = TestPlatform::new().await;
        }
        let result = measure(test.take().expect("Postgres"), &fixture).await;
        println!("W7 sample {index}: {result}");
    }
}

/// US-22.2: a move of a team with several open issues across the large-repository fixture fetches
/// the repository on the target while every issue keeps running on its source, cuts over only
/// once the target is ready, and resumes each issue on the target in its own session with its
/// uncommitted work restored from its checkpoint.
///
/// The shapes come from the code: the move's states `waiting_credential`, `prefetching` and
/// `cutting` and the issue states `pending`, `checkpointed` and `moved`
/// (`crates/gremlet-core/src/model.rs:427-470`), the move's operations `relocation.preflight`,
/// `relocation.start` and `relocation.get` with `{team_id, target_worker_id}` and every issue's
/// `run_id`, `session`, `checkpoint_id`, `restored_at` and `source_copy`
/// (`crates/gremlet-ops/src/ops/relocation.rs:205-300,378-420`), the cut-over that waits for the
/// source's checkpoint and the release that gives each cut run a resume trigger
/// (`crates/gremlet-ops/src/relocation.rs:1230-1300,1528-1560`), and the issue's session read
/// with its runs and attempts (`crates/gremlet-ops/src/ops/transcript.rs:203-330`).
#[tokio::test(flavor = "multi_thread")]
async fn us_22_2_a_move_across_the_large_fixture_continues_each_open_issue_in_its_session() {
    let full = std::env::var_os("GREMLET_W7_FIXTURE").map(PathBuf::from);
    let Some(test) = TestPlatform::new().await else {
        assert!(full.is_none(), "the W7 move requires Postgres");
        return;
    };
    let scratch = tempfile::tempdir().unwrap();
    let fixture = fixture(full.as_deref(), scratch.path());
    let result = move_across(test, &fixture).await;
    println!("W7 move: {result}");
}

/// The full-size fixture when `GREMLET_W7_FIXTURE` names one, else the small sample with the same
/// layout.
fn fixture(full: Option<&Path>, scratch: &Path) -> PathBuf {
    full.map_or_else(
        || {
            let path = scratch.join("fixture.git");
            let generator =
                Path::new(env!("CARGO_MANIFEST_DIR")).join("../../e2e/large-repository.py");
            assert!(
                std::process::Command::new("python3")
                    .arg(generator)
                    .arg(&path)
                    .args(["--profile", "smoke"])
                    .status()
                    .unwrap()
                    .success()
            );
            path
        },
        |path| path.canonicalize().unwrap(),
    )
}

async fn move_across(test: TestPlatform, fixture: &Path) -> Value {
    let platform = &test.platform;
    let org = test.organization("w7", "WSE").await;
    call(
        platform,
        &org,
        "organization_key.set",
        json!({ "harness": "codex", "api_key": "sk-test-not-a-real-key" }),
    )
    .await;
    let addr = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .unwrap()
        .local_addr()
        .unwrap();
    let served = serve_gateway(platform, addr, true).await;
    let origin = format!("http://{addr}");
    let laptop = real_worker_with_sessions(platform, &org, &origin, true, SCRIPT).await;
    let server = real_worker_with_sessions(platform, &org, &origin, true, SCRIPT).await;
    let source = Sample {
        platform,
        org: &org,
        worker: &laptop,
        fixture,
    };
    let target = Sample {
        platform,
        org: &org,
        worker: &server,
        fixture,
    };
    source.online(&[laptop.id, server.id]).await;
    let project = call(
        platform,
        &org,
        "project.create",
        json!({
            "name": "Move", "key": "MOVE", "repository": {
                "provider": "git", "remote_url": format!("file://{}", fixture.display()),
                "default_branch": "main"
            }
        }),
    )
    .await["id"]
        .clone();
    call(
        platform,
        &org,
        "workspace_policy.set",
        json!({
            "project_id": project, "mode": "worktree", "fetch": "blobless",
            "sparse_paths": [CONE], "max_workspaces": 3
        }),
    )
    .await;
    let team = source.team_on(&project, "Builders", Some(laptop.id)).await;
    let mut issues = Vec::new();
    for _ in 0..3 {
        issues.push(source.issue(&project, &team, "W7 carry").await);
    }
    // One issue at a time: a real worker in this fixture takes one attempt at a time, so each
    // issue's first run holds its own checkout, leaves the edit, and ends before the next starts.
    let mut sessions = Vec::new();
    for issue in &issues {
        source.ready(issue, true, 1).await;
        let checkout = wait("the source's checkout", || async {
            source
                .checkout(issue)
                .filter(|path| path.join(".w7-ready").is_file())
        })
        .await;
        edit(&checkout);
        std::fs::write(checkout.join(".w7-release"), "").unwrap();
        source.ended(issue).await;
        let page = call(platform, &org, "issue.session", json!({ "issue": issue })).await;
        assert_eq!(
            page["sessions"].as_array().unwrap().len(),
            1,
            "one session per issue before the move: {page}"
        );
        sessions.push(page["sessions"][0]["id"].clone());
    }
    // The first issue runs again and holds while the target fetches: the source stays active.
    call(
        platform,
        &org,
        "comment.add",
        json!({ "issue": issues[0], "body": "W7 carry" }),
    )
    .await;
    source.schedule().await;
    let active = wait("the first issue's run to hold again", || async {
        let run = source.run_on(&issues[0]).await;
        (run["state"] == "running").then_some(run)
    })
    .await;
    assert!(active["stop_reason"].is_null(), "{active}");

    let input = json!({ "team_id": team, "target_worker_id": server.id });
    let plan = call(platform, &org, "relocation.preflight", input.clone()).await;
    assert_eq!(plan["ready"], true, "{plan}");
    let planned = plan["issues"].as_array().unwrap();
    assert_eq!(
        planned.len(),
        issues.len(),
        "every open issue moves: {plan}"
    );
    for (index, issue) in issues.iter().enumerate() {
        let row = planned
            .iter()
            .find(|row| row["issue_id"] == issue.as_str())
            .unwrap_or_else(|| panic!("{issue} is not planned: {plan}"));
        assert_eq!(row["session"], "resume", "{row}");
        assert_eq!(row["source_worker_id"], laptop.id.to_string().as_str());
        assert_eq!(row["source_online"], true);
        if index == 0 {
            assert_eq!(row["run_id"], active["id"], "{row}");
        } else {
            assert!(
                row["run_id"].is_null(),
                "an idle issue moves without a run: {row}"
            );
        }
    }
    let moving = call(platform, &org, "relocation.start", input).await;
    assert_eq!(moving["state"], "prefetching", "{moving}");
    assert!(
        moving["hold_id"].is_null(),
        "nothing is stopped yet: {moving}"
    );
    let id = moving["id"].clone();
    let now = source.run_on(&issues[0]).await;
    assert_eq!(now["id"], active["id"], "{now}");
    assert_eq!(
        now["state"], "running",
        "the source keeps running before the target is ready: {now}"
    );
    assert!(now["stop_reason"].is_null(), "{now}");

    let start = Instant::now();
    let cutting = wait("the move to cut over", || async {
        source.pass().await;
        let row = source.relocation(&id).await;
        if row["state"] == "prefetching" {
            assert!(row["hold_id"].is_null(), "{row}");
            let run = source.run_on(&issues[0]).await;
            assert_eq!(
                run["state"], "running",
                "the source keeps its work while the target fetches: {row}"
            );
            assert!(run["stop_reason"].is_null(), "{run}");
            for issue in &issues {
                assert!(
                    target.checkout(issue).is_none(),
                    "the target takes no workspace before it is ready"
                );
            }
        }
        (row["state"] == "cutting").then_some(row)
    })
    .await;
    let prefetch = start.elapsed().as_secs_f64();
    assert!(
        target.promised() > 0,
        "the target fetched the repository before the cut-over"
    );
    assert_eq!(cutting["issues"].as_array().unwrap().len(), issues.len());
    let stopped = source.run_on(&issues[0]).await;
    assert_eq!(
        stopped["stop_reason"], "moving",
        "the cut-over stops the run: {stopped}"
    );
    for issue in &issues[1..] {
        let run = source.run_on(issue).await;
        assert_eq!(
            run["state"], "ended",
            "an idle issue's last run stays ended: {run}"
        );
    }

    let done = wait("the move to be done", || async {
        source.pass().await;
        let row = source.relocation(&id).await;
        (row["state"] == "done").then_some(row)
    })
    .await;
    assert!(done["missing"].is_null(), "{done}");
    let mut moved = Vec::new();
    for issue in &issues {
        let row = done["issues"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["issue_id"] == issue.as_str())
            .unwrap();
        assert_eq!(row["state"], "moved", "{done}");
        assert!(row["checkpoint_id"].is_string(), "{done}");
        assert_eq!(
            row["source_copy"], "kept",
            "the source keeps its copy until the target restores: {done}"
        );
        moved.push(row["checkpoint_id"].clone());
    }
    for issue in &issues[1..] {
        call(
            platform,
            &org,
            "comment.add",
            json!({ "issue": issue, "body": "W7 carry" }),
        )
        .await;
    }

    for (issue, session) in issues.iter().zip(&sessions) {
        let resumed = wait("the issue to resume on the target", || async {
            source.pass().await;
            let server = server.id.to_string();
            let page = call(
                platform,
                &org,
                "issue.transcript",
                json!({ "issue": issue, "limit": 1000 }),
            )
            .await;
            let started = page["items"]
                .as_array()
                .unwrap()
                .iter()
                .rev()
                .find(|event| {
                    event["kind"] == "run.started"
                        && event["payload"]["worker_id"] == server.as_str()
                })?;
            Some(started["run_id"].clone())
        })
        .await;
        let page = call(platform, &org, "issue.session", json!({ "issue": issue })).await;
        assert_eq!(
            page["sessions"].as_array().unwrap().len(),
            1,
            "one session, carried: {page}"
        );
        assert_eq!(page["sessions"][0]["id"], *session, "{page}");
        let runs = page["runs"].as_array().unwrap();
        let run = runs
            .iter()
            .find(|run| run["id"] == resumed)
            .unwrap_or_else(|| panic!("the target's run {resumed} is not in {page}"));
        for attempt in run["attempts"].as_array().unwrap_or(&Vec::new()) {
            assert_eq!(
                attempt["session_id"], *session,
                "the same session continues on the target: {run}"
            );
            assert_eq!(
                attempt["worker_id"],
                server.id.to_string().as_str(),
                "the issue runs on the target now: {run}"
            );
        }
        // The restore is the product's, and its own signal is the attempt on the target reaching
        // running: the workspace is prepared before the harness starts, so only then are the
        // file's bytes guaranteed to be there. Reading the checkout as soon as it appears races
        // `git restore`, which writes one path at a time.
        wait("the target's run to reach running", || async {
            source.pass().await;
            let run = call(platform, &org, "run.get", json!({ "run_id": resumed })).await;
            (run["state"] == "running").then_some(())
        })
        .await;
        let checkout = target
            .checkout(issue)
            .expect("the restored workspace is on the target");
        verify_edits(|path| std::fs::read_to_string(checkout.join(path)).unwrap());
        assert!(
            !checkout.join("projects/0001").exists(),
            "the restored workspace keeps its sparse cone"
        );
        std::fs::write(checkout.join(".w7-release"), "").unwrap();
        source.ended(issue).await;
    }

    let released = wait("the source's copies to be released", || async {
        source.pass().await;
        let row = source.relocation(&id).await;
        let released = row["issues"]
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row["source_copy"] == "released");
        released.then_some(row)
    })
    .await;
    assert!(
        released["issues"]
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row["restored_at"].is_string()),
        "each issue restored on the target: {released}"
    );
    for issue in &issues {
        wait("the source's copy of an issue to go", || async {
            source.checkout(issue).is_none().then_some(())
        })
        .await;
    }
    let after = call(platform, &org, "team.get", json!({ "team_id": team })).await;
    assert_eq!(
        after["target_worker_id"],
        server.id.to_string().as_str(),
        "{after}"
    );
    let result = json!({
        "issues": issues.len(), "prefetch_s": prefetch,
        "promised_on_target": target.promised(), "sessions": sessions,
        "checkpoints": moved
    });
    drop((laptop, server));
    served.stop().await;
    test.drop().await;
    result
}
