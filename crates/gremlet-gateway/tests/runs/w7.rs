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
        self.call(
            "workspace_policy.set",
            json!({
                "project_id": project, "worker_id": self.worker.id, "mode": mode,
                "fetch": "blobless", "sparse_paths": [CONE], "max_workspaces": limit
            }),
        )
        .await;
        project
    }

    async fn team(&self, project: &Value, name: &str) -> Value {
        self.call(
            "team.create",
            json!({
                "project_id": project, "name": name, "harness": "codex", "repo_access": "write",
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
    let fixture = full.as_ref().map_or_else(
        || {
            let path = scratch.path().join("fixture.git");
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
    );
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
