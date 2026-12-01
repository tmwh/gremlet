//! The shared and existing modes of the workspace policy (architecture section 7.7, W4), against
//! local repositories served over `file://`: writing teams take turns on one checkout per project,
//! each issue's work is put away and brought back exactly, and a member's own checkout is never
//! reset, cleaned, or stashed over. The end-to-end form of US-19.3 waits for the gateway's run
//! frames; these are its worker half.

#![allow(clippy::unwrap_used)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use gremlet_harness::host::HostRuntime;
use gremlet_proto::v1;
use gremlet_worker::{PlainWorktrees, PrepareError, WorkspacePreparer, register_checkout};

fn git(dir: &Path, args: &[&str]) -> String {
    let output = std::process::Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_AUTHOR_NAME", "Test")
        .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
        .env("GIT_COMMITTER_NAME", "Test")
        .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
        .output()
        .expect("git runs");
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap()
}

struct Fixture {
    dir: tempfile::TempDir,
    url: String,
    root: PathBuf,
    runtime: HostRuntime,
    preparer: PlainWorktrees,
}

impl Fixture {
    /// A repository that ignores `build/` and `.env`.
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source");
        std::fs::create_dir_all(&source).unwrap();
        git(&source, &["init", "--quiet", "-b", "main"]);
        git(&source, &["config", "uploadpack.allowFilter", "true"]);
        git(
            &source,
            &["config", "uploadpack.allowAnySHA1InWant", "true"],
        );
        for (path, text) in [
            ("README.md", "readme\n"),
            (".gitignore", "build/\n.env\n"),
            ("src/main.rs", "fn main() {}\n"),
        ] {
            let file = source.join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        }
        git(&source, &["add", "--all"]);
        git(&source, &["commit", "--quiet", "-m", "first"]);
        let url = format!("file://{}", source.display());
        let root = dir.path().join("worker");
        let runtime = HostRuntime::new(&root, BTreeMap::new());
        let preparer = PlainWorktrees::new(&root);
        Self {
            dir,
            url,
            root,
            runtime,
            preparer,
        }
    }

    fn spec(&self, workspace_id: &str, policy: v1::WorkspacePolicy) -> v1::WorkspaceSpec {
        v1::WorkspaceSpec {
            workspace_id: workspace_id.into(),
            runtime: "host_dir".into(),
            project_id: "prj-1".into(),
            policy: Some(policy),
            repositories: vec![v1::RepositorySpec {
                url: self.url.clone(),
                base_ref: "main".into(),
                path: "app".into(),
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    async fn admit(&self, spec: &v1::WorkspaceSpec, in_use: &[&str]) -> Result<(), PrepareError> {
        let in_use: BTreeSet<String> = in_use.iter().map(|s| (*s).to_owned()).collect();
        self.preparer.admit(&self.runtime, spec, &in_use).await
    }

    /// Admit and prepare; returns the workspace root the harness would start in.
    async fn ready(&self, spec: &v1::WorkspaceSpec, in_use: &[&str]) -> PathBuf {
        self.admit(spec, in_use)
            .await
            .expect("the checkout is free");
        let handle = self
            .preparer
            .prepare(&self.runtime, spec)
            .await
            .expect("the workspace is prepared");
        gremlet_harness::WorkspaceRuntime::paths(&self.runtime, &handle).outside
    }

    /// A member's own clone of the repository, registered on the worker.
    async fn member(&self) -> PathBuf {
        let member = self.dir.path().join("member");
        git(
            self.dir.path(),
            &["clone", "--quiet", &self.url, member.to_str().unwrap()],
        );
        register_checkout(&self.root, &member, Some(&self.url))
            .await
            .expect("the checkout registers");
        std::fs::canonicalize(member).unwrap()
    }
}

fn shared(ignored: v1::IgnoredFiles) -> v1::WorkspacePolicy {
    let mut policy = v1::WorkspacePolicy {
        mode: v1::WorkspaceMode::Shared.into(),
        ..Default::default()
    };
    policy.set_ignored_files(ignored);
    policy
}

fn existing() -> v1::WorkspacePolicy {
    v1::WorkspacePolicy {
        mode: v1::WorkspaceMode::Existing.into(),
        ..Default::default()
    }
}

/// Everything a member could lose in a checkout: where `HEAD` is, the status, the stash, and
/// the bytes of every file but `.git`.
fn state_of(dir: &Path) -> (String, String, String, BTreeMap<String, Vec<u8>>) {
    let mut files = BTreeMap::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(next) = stack.pop() {
        for entry in std::fs::read_dir(&next).unwrap().flatten() {
            if entry.file_name() == ".git" {
                continue;
            }
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else {
                let name = path.strip_prefix(dir).unwrap().display().to_string();
                files.insert(name, std::fs::read(&path).unwrap());
            }
        }
    }
    (
        git(dir, &["rev-parse", "--symbolic-full-name", "HEAD"])
            + " "
            + &git(dir, &["rev-parse", "HEAD"]),
        git(dir, &["status", "--porcelain", "--ignored"]),
        git(dir, &["stash", "list"]),
        files,
    )
}

/// US-19.3, worker side: with the shared-checkout mode, a second writing team's issue waits
/// while the first holds the checkout; at the hand-over the first issue's tracked and untracked
/// work is put away and the tree cleaned, the second starts on its own branch with nothing of
/// the first visible, and the first gets its work back exactly when its turn comes again.
#[tokio::test]
async fn us_19_3_writing_teams_take_turns_on_one_shared_checkout() {
    let fixture = Fixture::new();
    let policy = shared(v1::IgnoredFiles::Keep);
    let root_a = fixture.ready(&fixture.spec("ws-a", policy), &[]).await;
    let app = root_a.join("app");
    assert_eq!(git(&app, &["branch", "--show-current"]), "gremlet/ws-a");
    assert_eq!(
        fixture.preparer.directory(&fixture.runtime, "ws-a").await,
        Some(app.clone()),
        "TMW-116: the terminal opens in the one checkout"
    );

    std::fs::write(app.join("README.md"), "changed by a\n").unwrap();
    std::fs::write(app.join("src/lib.rs"), "pub fn a() {}\n").unwrap();
    git(&app, &["add", "src/lib.rs"]);
    git(&app, &["commit", "--quiet", "-m", "a's commit"]);
    std::fs::write(app.join("a-notes.txt"), "a's scratch\n").unwrap();
    std::fs::create_dir_all(app.join("build")).unwrap();
    std::fs::write(app.join("build/out.o"), "object\n").unwrap();
    let a_head = git(&app, &["rev-parse", "HEAD"]);

    let busy = fixture
        .admit(&fixture.spec("ws-b", policy), &["ws-a"])
        .await
        .unwrap_err();
    assert_eq!(busy.blocked_reason(), v1::BlockedReason::CheckoutBusy);
    assert!(busy.to_string().contains("ws-a"), "{busy}");
    assert_eq!(read(&app.join("README.md")), "changed by a\n");

    let root_b = fixture.ready(&fixture.spec("ws-b", policy), &[]).await;
    assert_eq!(root_b, root_a, "one checkout per project");
    assert_eq!(git(&app, &["branch", "--show-current"]), "gremlet/ws-b");
    assert_eq!(read(&app.join("README.md")), "readme\n");
    assert!(!app.join("a-notes.txt").exists());
    assert!(!app.join("src/lib.rs").exists());
    assert_eq!(git(&app, &["status", "--porcelain"]), "");
    assert_eq!(
        read(&app.join("build/out.o")),
        "object\n",
        "ignored files are kept for the next build"
    );
    std::fs::write(app.join("b-notes.txt"), "b's scratch\n").unwrap();

    let report = fixture.preparer.report(&BTreeSet::new()).await;
    let parts = &report.projects[0].parts;
    let checkout_parts: Vec<_> = parts
        .iter()
        .filter(|p| p.kind() == v1::DiskPartKind::Workspace)
        .collect();
    assert_eq!(checkout_parts.len(), 1, "{parts:?}");
    assert!(checkout_parts[0].bytes > 0);
    assert_eq!(report.projects[0].workspaces, 1);
    let parked: Vec<_> = parts
        .iter()
        .filter(|p| p.kind() == v1::DiskPartKind::Parked)
        .map(|p| p.workspace_id.as_str())
        .collect();
    assert_eq!(parked, ["ws-a"]);

    fixture.ready(&fixture.spec("ws-a", policy), &[]).await;
    assert_eq!(git(&app, &["branch", "--show-current"]), "gremlet/ws-a");
    assert_eq!(git(&app, &["rev-parse", "HEAD"]), a_head);
    assert_eq!(read(&app.join("README.md")), "changed by a\n");
    assert_eq!(read(&app.join("a-notes.txt")), "a's scratch\n");
    assert!(!app.join("b-notes.txt").exists());
    let status = git(&app, &["status", "--porcelain"]);
    assert_eq!(status.lines().count(), 2, "{status}");
    assert!(status.contains("M README.md"), "{status}");
    assert!(status.contains("?? a-notes.txt"), "{status}");

    let mirror = std::fs::read_dir(fixture.root.join("repos"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let parked_refs = git(&mirror, &["for-each-ref", "refs/gremlet/parked"]);
    assert!(parked_refs.contains("ws-b"), "{parked_refs}");
    assert!(!parked_refs.contains("ws-a"), "{parked_refs}");
}

/// US-19.3, worker side: with `ignored_files = clean`, the next team starts from a tree with
/// nothing ignored in it; a closed issue's work leaves the checkout and its parked state goes.
#[tokio::test]
async fn us_19_3_a_clean_hand_over_removes_ignored_files_and_a_closed_issue_leaves_nothing() {
    let fixture = Fixture::new();
    let policy = shared(v1::IgnoredFiles::Clean);
    let root = fixture.ready(&fixture.spec("ws-a", policy), &[]).await;
    let app = root.join("app");
    std::fs::create_dir_all(app.join("build")).unwrap();
    std::fs::write(app.join("build/out.o"), "object\n").unwrap();
    std::fs::write(app.join("a-notes.txt"), "a's scratch\n").unwrap();

    fixture.ready(&fixture.spec("ws-b", policy), &[]).await;
    assert!(!app.join("build").exists());
    assert!(!app.join("a-notes.txt").exists());

    std::fs::write(app.join("b-notes.txt"), "b's scratch\n").unwrap();
    fixture
        .preparer
        .release(
            &fixture.runtime,
            &gremlet_harness::WorkspaceHandle { key: "ws-b".into() },
        )
        .await
        .unwrap();
    assert!(app.exists(), "the shared checkout stays");
    assert!(!app.join("b-notes.txt").exists());

    fixture
        .preparer
        .release(
            &fixture.runtime,
            &gremlet_harness::WorkspaceHandle { key: "ws-a".into() },
        )
        .await
        .unwrap();
    let mirror = std::fs::read_dir(fixture.root.join("repos"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    assert_eq!(git(&mirror, &["for-each-ref", "refs/gremlet/parked"]), "");
}

/// W4, existing mode: a member's checkout with uncommitted changes of the member's own, or in
/// the middle of a merge, refuses the assignment with a named cause and is left exactly as it
/// was.
#[tokio::test]
async fn an_existing_checkout_with_the_members_own_work_is_refused_and_untouched() {
    let fixture = Fixture::new();
    let member = fixture.member().await;
    std::fs::write(member.join("README.md"), "the member's edit\n").unwrap();
    std::fs::write(member.join("todo.txt"), "the member's notes\n").unwrap();
    git(&member, &["stash", "list"]);
    let before = state_of(&member);

    let refused = fixture
        .admit(&fixture.spec("ws-1", existing()), &[])
        .await
        .unwrap_err();
    assert_eq!(refused.blocked_reason(), v1::BlockedReason::CheckoutDirty);
    let message = refused.to_string();
    assert!(
        message.contains("README.md") && message.contains("todo.txt"),
        "{message}"
    );
    assert_eq!(state_of(&member), before);

    git(&member, &["checkout", "--quiet", "--", "README.md"]);
    std::fs::remove_file(member.join("todo.txt")).unwrap();
    git(&member, &["switch", "--quiet", "-c", "other"]);
    std::fs::write(member.join("README.md"), "other side\n").unwrap();
    git(&member, &["commit", "--quiet", "-am", "other"]);
    git(&member, &["switch", "--quiet", "main"]);
    std::fs::write(member.join("README.md"), "this side\n").unwrap();
    git(&member, &["commit", "--quiet", "-am", "this"]);
    let merge = std::process::Command::new("git")
        .args(["merge", "--quiet", "other"])
        .current_dir(&member)
        .env("GIT_AUTHOR_NAME", "Test")
        .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
        .env("GIT_COMMITTER_NAME", "Test")
        .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
        .output()
        .unwrap();
    assert!(!merge.status.success(), "the merge conflicts");
    let before = state_of(&member);
    let refused = fixture
        .admit(&fixture.spec("ws-1", existing()), &[])
        .await
        .unwrap_err();
    assert_eq!(
        refused.blocked_reason(),
        v1::BlockedReason::CheckoutUnfinished
    );
    assert!(refused.to_string().contains("merge"), "{refused}");
    assert_eq!(state_of(&member), before);
}

/// W4, existing mode: a run works in the member's own checkout on the issue's branch; once
/// nothing of the issue runs, the member's branch, unpushed commit, ignored files, and stash are
/// exactly as the member left them, and the issue's work comes back at its next run.
#[tokio::test]
async fn an_existing_checkout_is_given_back_as_the_member_left_it() {
    let fixture = Fixture::new();
    let member = fixture.member().await;
    git(&member, &["switch", "--quiet", "-c", "feature"]);
    std::fs::write(member.join("src/feature.rs"), "pub fn f() {}\n").unwrap();
    git(&member, &["add", "src/feature.rs"]);
    git(&member, &["commit", "--quiet", "-m", "unpushed work"]);
    std::fs::write(member.join("README.md"), "stashed\n").unwrap();
    git(&member, &["stash", "--quiet"]);
    std::fs::write(member.join(".env"), "TOKEN=local\n").unwrap();
    std::fs::create_dir_all(member.join("build")).unwrap();
    std::fs::write(member.join("build/cache"), "warm\n").unwrap();
    let before = state_of(&member);

    let root = fixture.ready(&fixture.spec("ws-1", existing()), &[]).await;
    let app = root.join("app");
    assert_eq!(std::fs::canonicalize(&app).unwrap(), member);
    assert_eq!(git(&member, &["branch", "--show-current"]), "gremlet/ws-1");
    assert_eq!(
        git(&member, &["rev-parse", "HEAD"]),
        git(&member, &["rev-parse", "main"]),
        "the issue's branch starts from its base"
    );
    std::fs::write(app.join("README.md"), "the agent's edit\n").unwrap();
    std::fs::write(app.join("agent.txt"), "the agent's notes\n").unwrap();

    fixture
        .preparer
        .settle(&fixture.runtime, &BTreeSet::from(["ws-1".to_owned()]))
        .await;
    assert_eq!(
        git(&member, &["branch", "--show-current"]),
        "gremlet/ws-1",
        "a holder that still runs keeps the checkout"
    );

    fixture
        .preparer
        .settle(&fixture.runtime, &BTreeSet::new())
        .await;
    assert_eq!(state_of(&member), before);
    assert!(git(&member, &["for-each-ref", "refs/gremlet/parked"]).contains("ws-1"));

    fixture.ready(&fixture.spec("ws-1", existing()), &[]).await;
    assert_eq!(read(&member.join("README.md")), "the agent's edit\n");
    assert_eq!(read(&member.join("agent.txt")), "the agent's notes\n");
    fixture
        .preparer
        .settle(&fixture.runtime, &BTreeSet::new())
        .await;
    assert_eq!(state_of(&member), before);

    let report = fixture.preparer.report(&BTreeSet::new()).await;
    let holding = report
        .repositories
        .iter()
        .find(|r| r.url == fixture.url)
        .unwrap();
    assert_eq!(holding.checkout_path, member.display().to_string());
}

/// The recovery refs of a repository, oldest first.
fn recovery_refs(dir: &Path, workspace_id: &str) -> Vec<String> {
    let refs = git(
        dir,
        &[
            "for-each-ref",
            "--sort=refname",
            "--format=%(refname)",
            &format!("refs/gremlet/recovery/{workspace_id}"),
        ],
    );
    refs.lines().map(str::to_owned).collect()
}

/// TMW-65, existing mode: a file the member creates in their own checkout while an issue holds
/// it is never lost. Giving the checkout back and closing the issue each save it under a
/// recovery ref first, take out only what was saved, and the member restores it from that ref.
/// Recovery refs older than 30 days go when the next one is made.
#[tokio::test]
async fn a_file_the_member_creates_while_an_issue_holds_the_checkout_is_kept_under_a_recovery_ref()
{
    let fixture = Fixture::new();
    let member = fixture.member().await;
    let old = git(&member, &["rev-parse", "HEAD"]);
    git(
        &member,
        &["update-ref", "refs/gremlet/recovery/ws-old/1000-0", &old],
    );
    let before = state_of(&member);

    let root = fixture.ready(&fixture.spec("ws-1", existing()), &[]).await;
    let app = root.join("app");
    std::fs::write(app.join("agent.txt"), "the agent's notes\n").unwrap();
    std::fs::write(member.join("member-notes.txt"), "written by the member\n").unwrap();

    fixture
        .preparer
        .settle(&fixture.runtime, &BTreeSet::new())
        .await;
    assert_eq!(state_of(&member), before, "the checkout is given back");
    assert!(
        recovery_refs(&member, "ws-old").is_empty(),
        "a recovery ref older than 30 days goes"
    );
    let given_back = recovery_refs(&member, "ws-1");
    assert_eq!(given_back.len(), 1, "{given_back:?}");
    assert_eq!(
        git(
            &member,
            &["show", &format!("{}:member-notes.txt", given_back[0])]
        ),
        "written by the member"
    );
    git(
        &member,
        &[
            "restore",
            "--source",
            &given_back[0],
            "--",
            "member-notes.txt",
        ],
    );
    assert_eq!(
        read(&member.join("member-notes.txt")),
        "written by the member\n"
    );
    std::fs::remove_file(member.join("member-notes.txt")).unwrap();

    fixture.ready(&fixture.spec("ws-1", existing()), &[]).await;
    assert_eq!(read(&app.join("agent.txt")), "the agent's notes\n");
    std::fs::write(member.join("second.txt"), "also the member's\n").unwrap();
    fixture
        .preparer
        .release(
            &fixture.runtime,
            &gremlet_harness::WorkspaceHandle { key: "ws-1".into() },
        )
        .await
        .unwrap();
    assert_eq!(
        state_of(&member),
        before,
        "a closed issue gives the checkout back"
    );
    let refs = recovery_refs(&member, "ws-1");
    assert_eq!(refs.len(), 2, "{refs:?}");
    let released = refs.iter().find(|r| **r != given_back[0]).unwrap();
    assert_eq!(
        git(&member, &["show", &format!("{released}:second.txt")]),
        "also the member's"
    );
    assert_eq!(
        git(&member, &["show", &format!("{released}:agent.txt")]),
        "the agent's notes"
    );
    git(
        &member,
        &["restore", "--source", released, "--", "second.txt"],
    );
    assert_eq!(read(&member.join("second.txt")), "also the member's\n");
    assert_eq!(git(&member, &["for-each-ref", "refs/gremlet/parked"]), "");
}

/// TMW-65, shared mode: a closed issue's uncommitted work leaves Gremlet's own checkout only
/// after a copy is saved under a recovery ref in the repository's mirror.
#[tokio::test]
async fn a_closed_issues_uncommitted_work_in_the_shared_checkout_is_kept_under_a_recovery_ref() {
    let fixture = Fixture::new();
    let policy = shared(v1::IgnoredFiles::Keep);
    let root = fixture.ready(&fixture.spec("ws-a", policy), &[]).await;
    let app = root.join("app");
    std::fs::write(app.join("README.md"), "changed by a\n").unwrap();
    std::fs::write(app.join("a-notes.txt"), "a's scratch\n").unwrap();

    fixture
        .preparer
        .release(
            &fixture.runtime,
            &gremlet_harness::WorkspaceHandle { key: "ws-a".into() },
        )
        .await
        .unwrap();
    assert_eq!(git(&app, &["status", "--porcelain"]), "");
    let mirror = std::fs::read_dir(fixture.root.join("repos"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let refs = recovery_refs(&mirror, "ws-a");
    assert_eq!(refs.len(), 1, "{refs:?}");
    assert_eq!(
        git(&mirror, &["show", &format!("{}:a-notes.txt", refs[0])]),
        "a's scratch"
    );
    assert_eq!(
        git(&mirror, &["show", &format!("{}:README.md", refs[0])]),
        "changed by a"
    );
}
