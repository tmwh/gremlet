//! What a run changed in its workspace (architecture section 6.5, WP-21): per checkout, the
//! branch and its base, the commits since the base, and the committed and uncommitted files with
//! their diffs, bounded in size. The worker sends it at the run's end so that the platform can
//! show it while the worker is offline.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use gremlet_proto::v1;

use super::sync::SessionRemote;

/// The most one file's diff may hold.
pub const DIFF_LIMIT_BYTES: usize = 256 * 1024;
/// The most diff text one report holds.
pub const REPORT_DIFF_LIMIT_BYTES: usize = 4 * 1024 * 1024;
/// The most diffs stored for one list of a checkout.
pub const MAX_DIFFS: usize = 300;
/// The most files one list holds.
pub const MAX_FILES: usize = 1000;
/// The most commits a checkout lists.
pub const MAX_COMMITS: usize = 200;
/// A file whose numbers of lines added and removed pass this is not diffed at all.
const MAX_DIFF_LINES: u64 = 20_000;
/// The most one side of a document file's text may hold.
pub const DOCUMENT_LIMIT_BYTES: usize = 256 * 1024;
/// The most document text one report holds, apart from its diffs.
pub const REPORT_DOCUMENT_LIMIT_BYTES: usize = 4 * 1024 * 1024;
/// The extensions of the files whose texts a report carries, for a rendered preview.
const DOCUMENT_EXTENSIONS: [&str; 6] = ["md", "markdown", "mdx", "txt", "rst", "adoc"];

/// The longest a run's end waits for its changes to be read.
const COLLECT_TIMEOUT: Duration = Duration::from_secs(60);

/// Read what the run changed in each checkout of its workspace under `root` and send it to the
/// platform. A failure is logged: the run ends either way.
pub async fn report(
    remote: &dyn SessionRemote,
    root: &Path,
    spec: &v1::WorkspaceSpec,
    run_id: &str,
    attempt: u32,
) {
    let Ok(repositories) =
        tokio::time::timeout(COLLECT_TIMEOUT, collect(root, &spec.repositories)).await
    else {
        tracing::warn!(run_id, "reading the run's changes took too long");
        return;
    };
    if repositories.is_empty() {
        return;
    }
    let changes = v1::WorkspaceChanges {
        run_id: run_id.to_owned(),
        attempt,
        workspace_id: spec.workspace_id.clone(),
        repositories,
    };
    if let Err(error) = remote.put_changes(&changes).await {
        tracing::warn!(%error, run_id, "could not report the run's changes");
    }
}

/// The changes of every checkout of a workspace under `root`. Diff text is shared out in order, up
/// to the report's limits.
pub async fn collect(
    root: &Path,
    repositories: &[v1::RepositorySpec],
) -> Vec<v1::RepositoryChanges> {
    let mut budget = REPORT_DIFF_LIMIT_BYTES;
    let mut documents = REPORT_DOCUMENT_LIMIT_BYTES;
    let mut collected = Vec::new();
    for repository in repositories {
        let Some(path) = super::checkpoint::checkout_path(repository) else {
            continue;
        };
        let path = path.as_str();
        let dir = root.join(path);
        if !dir.join(".git").exists() {
            continue;
        }
        match checkout(&dir, path, repository, &mut budget, &mut documents).await {
            Some(changes) => collected.push(changes),
            None => {
                tracing::warn!(checkout = %dir.display(), "could not read the checkout's changes")
            }
        }
    }
    collected
}

async fn checkout(
    dir: &Path,
    path: &str,
    repository: &v1::RepositorySpec,
    budget: &mut usize,
    documents: &mut usize,
) -> Option<v1::RepositoryChanges> {
    let head = git_text(dir, &["rev-parse", "--verify", "--quiet", "HEAD"]).await?;
    let branch = git_text(dir, &["symbolic-ref", "--quiet", "--short", "HEAD"])
        .await
        .unwrap_or_default();
    let base = base(dir, &repository.base_ref, &branch).await;
    let pushed = if branch.is_empty() {
        None
    } else {
        let spec = format!("refs/remotes/origin/{branch}^{{commit}}");
        git_text(dir, &["rev-parse", "--verify", "--quiet", &spec]).await
    };
    let mut changes = v1::RepositoryChanges {
        repository_id: repository.repository_id.clone(),
        url: repository.url.clone(),
        path: path.to_owned(),
        branch,
        base_ref: repository.base_ref.clone(),
        base_sha: base.clone().unwrap_or_default(),
        head_sha: head.clone(),
        pushed_sha: pushed.unwrap_or_default(),
        ..v1::RepositoryChanges::default()
    };
    if let Some(base) = &base {
        let range = format!("{base}..HEAD");
        let limit = format!("-n{}", MAX_COMMITS + 1);
        let log = git_bytes(
            dir,
            &[
                "log",
                "--no-color",
                "-z",
                "--format=%H%x1f%an%x1f%ae%x1f%at%x1f%s",
                &limit,
                &range,
            ],
            false,
        )
        .await
        .unwrap_or_default();
        let mut commits: Vec<v1::CommitSummary> = String::from_utf8_lossy(&log)
            .split('\0')
            .filter(|entry| !entry.trim().is_empty())
            .filter_map(|entry| {
                let mut fields = entry.trim_start_matches('\n').split('\x1f');
                Some(v1::CommitSummary {
                    sha: fields.next()?.to_owned(),
                    author_name: fields.next()?.to_owned(),
                    author_email: fields.next()?.to_owned(),
                    authored_at: fields
                        .next()?
                        .parse::<i64>()
                        .ok()
                        .map(|seconds| prost_types::Timestamp { seconds, nanos: 0 }),
                    subject: fields.next().unwrap_or_default().to_owned(),
                })
            })
            .collect();
        changes.commits_truncated = commits.len() > MAX_COMMITS;
        commits.truncate(MAX_COMMITS);
        changes.commits = commits;
        let (mut files, truncated) = listed(dir, &[base.as_str(), "HEAD"], budget).await;
        fill_documents(dir, &mut files, base, Some("HEAD"), documents).await;
        changes.committed = files;
        changes.files_truncated |= truncated;
    }
    let (mut files, mut truncated) = listed(dir, &["HEAD"], budget).await;
    let untracked = git_bytes(
        dir,
        &["ls-files", "-z", "--others", "--exclude-standard"],
        false,
    )
    .await
    .unwrap_or_default();
    let mut stored = files
        .iter()
        .filter(|f| f.diff() == v1::DiffState::Stored)
        .count();
    for path in String::from_utf8_lossy(&untracked)
        .split('\0')
        .filter(|p| !p.is_empty())
    {
        if files.len() >= MAX_FILES {
            truncated = true;
            break;
        }
        let numstat = git_bytes(
            dir,
            &[
                "diff",
                "--no-ext-diff",
                "--no-textconv",
                "--no-index",
                "--numstat",
                "--",
                "/dev/null",
                path,
            ],
            true,
        )
        .await
        .unwrap_or_default();
        let (additions, deletions, binary) = counts(&String::from_utf8_lossy(&numstat));
        let mut file = v1::FileChange {
            path: path.to_owned(),
            status: v1::FileStatus::Untracked.into(),
            additions,
            deletions,
            binary,
            ..v1::FileChange::default()
        };
        fill_diff(
            dir,
            &mut file,
            &[
                "diff",
                "--no-ext-diff",
                "--no-textconv",
                "--no-color",
                "--no-index",
                "--",
                "/dev/null",
                path,
            ],
            &mut stored,
            budget,
        )
        .await;
        files.push(file);
    }
    fill_documents(dir, &mut files, "HEAD", None, documents).await;
    changes.uncommitted = files;
    changes.files_truncated |= truncated;
    Some(changes)
}

fn is_document(path: &str) -> bool {
    Path::new(path)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            DOCUMENT_EXTENSIONS
                .iter()
                .any(|known| extension.eq_ignore_ascii_case(known))
        })
}

/// Give each document file of a list its text before, read at `before`, and after, read at
/// `after` or from the working tree; both or neither, while the report's budget lasts.
async fn fill_documents(
    dir: &Path,
    files: &mut [v1::FileChange],
    before: &str,
    after: Option<&str>,
    budget: &mut usize,
) {
    for file in files {
        if file.binary || !is_document(&file.path) {
            continue;
        }
        let status = file.status();
        let old = if matches!(status, v1::FileStatus::Added | v1::FileStatus::Untracked) {
            None
        } else {
            let path = if file.old_path.is_empty() {
                &file.path
            } else {
                &file.old_path
            };
            let Some(text) = document_text(dir, Some(before), path).await else {
                continue;
            };
            Some(text)
        };
        let new = if status == v1::FileStatus::Deleted {
            None
        } else {
            let Some(text) = document_text(dir, after, &file.path).await else {
                continue;
            };
            Some(text)
        };
        let size = old.as_ref().map_or(0, Vec::len) + new.as_ref().map_or(0, Vec::len);
        if size > *budget {
            continue;
        }
        *budget -= size;
        file.before_text = old;
        file.after_text = new;
    }
}

/// A document's text at a commit, or in the working tree; nothing when it is over the limit or
/// is not a regular file there.
async fn document_text(dir: &Path, at: Option<&str>, path: &str) -> Option<Vec<u8>> {
    let text = match at {
        Some(commit) => {
            let object = format!("{commit}:{path}");
            let size: usize = git_text(dir, &["cat-file", "-s", &object])
                .await?
                .parse()
                .ok()?;
            if size > DOCUMENT_LIMIT_BYTES {
                return None;
            }
            git_bytes(dir, &["cat-file", "blob", &object], false).await?
        }
        None => {
            let file = dir.join(path);
            let metadata = tokio::fs::symlink_metadata(&file).await.ok()?;
            if !metadata.is_file() || metadata.len() > DOCUMENT_LIMIT_BYTES as u64 {
                return None;
            }
            tokio::fs::read(&file).await.ok()?
        }
    };
    (text.len() <= DOCUMENT_LIMIT_BYTES).then_some(text)
}

/// Where the checkout's branch left its base: the merge base of HEAD with the base the workspace
/// was made from, found the way the preparer finds it. A copy made outside the mirror has no
/// remote branches, so its branch's first reflog entry, the commit it was made at, stands in.
async fn base(dir: &Path, base_ref: &str, branch: &str) -> Option<String> {
    let candidates = if base_ref.is_empty() {
        vec![
            "refs/remotes/origin/HEAD".to_owned(),
            "refs/remotes/origin/main".to_owned(),
            "refs/remotes/origin/master".to_owned(),
        ]
    } else {
        vec![
            format!("refs/remotes/origin/{base_ref}"),
            base_ref.to_owned(),
        ]
    };
    for candidate in candidates {
        let spec = format!("{candidate}^{{commit}}");
        if git_text(dir, &["rev-parse", "--verify", "--quiet", &spec])
            .await
            .is_some()
        {
            return git_text(dir, &["merge-base", "HEAD", &candidate]).await;
        }
    }
    if branch.is_empty() {
        return None;
    }
    let reflog = git_text(
        dir,
        &[
            "reflog",
            "show",
            "--format=%H",
            &format!("refs/heads/{branch}"),
        ],
    )
    .await?;
    let first = reflog.lines().last()?.trim().to_owned();
    git_text(dir, &["merge-base", "HEAD", &first]).await
}

/// The files changed between the commits named, or between one commit and the working tree, with
/// their diffs while the budget lasts; and whether the list was cut.
async fn listed(dir: &Path, range: &[&str], budget: &mut usize) -> (Vec<v1::FileChange>, bool) {
    let mut args = vec![
        "diff",
        "--no-ext-diff",
        "--no-textconv",
        "-z",
        "-M",
        "--name-status",
    ];
    args.extend_from_slice(range);
    let names = git_bytes(dir, &args, false).await.unwrap_or_default();
    let mut args = vec![
        "diff",
        "--no-ext-diff",
        "--no-textconv",
        "-z",
        "-M",
        "--numstat",
    ];
    args.extend_from_slice(range);
    let numbers = git_bytes(dir, &args, false).await.unwrap_or_default();
    let numbers = numstat(&String::from_utf8_lossy(&numbers));
    let names = String::from_utf8_lossy(&names).into_owned();
    let mut fields = names.split('\0').filter(|f| !f.is_empty());
    let mut files = Vec::new();
    let mut truncated = false;
    let mut stored = 0;
    while let Some(status) = fields.next() {
        let (status, old_path, path) = match status.chars().next() {
            Some(kind @ ('R' | 'C')) => {
                let (Some(old), Some(new)) = (fields.next(), fields.next()) else {
                    break;
                };
                let status = if kind == 'R' {
                    v1::FileStatus::Renamed
                } else {
                    v1::FileStatus::Copied
                };
                (status, old.to_owned(), new.to_owned())
            }
            Some(kind) => {
                let Some(path) = fields.next() else { break };
                let status = match kind {
                    'A' => v1::FileStatus::Added,
                    'D' => v1::FileStatus::Deleted,
                    'T' => v1::FileStatus::TypeChanged,
                    _ => v1::FileStatus::Modified,
                };
                (status, String::new(), path.to_owned())
            }
            None => break,
        };
        if files.len() >= MAX_FILES {
            truncated = true;
            break;
        }
        let (additions, deletions, binary) = numbers.get(&path).copied().unwrap_or((0, 0, false));
        let mut file = v1::FileChange {
            path: path.clone(),
            old_path: old_path.clone(),
            status: status.into(),
            additions,
            deletions,
            binary,
            ..v1::FileChange::default()
        };
        let mut args = vec!["diff", "--no-ext-diff", "--no-textconv", "--no-color", "-M"];
        args.extend_from_slice(range);
        args.push("--");
        if !old_path.is_empty() {
            args.push(&old_path);
        }
        args.push(&path);
        fill_diff(dir, &mut file, &args, &mut stored, budget).await;
        files.push(file);
    }
    (files, truncated)
}

/// Read the diff of `file` with the git `args`, and keep it when it fits.
async fn fill_diff(
    dir: &Path,
    file: &mut v1::FileChange,
    args: &[&str],
    stored: &mut usize,
    budget: &mut usize,
) {
    if file.binary {
        file.diff = v1::DiffState::Binary.into();
        return;
    }
    if u64::from(file.additions) + u64::from(file.deletions) > MAX_DIFF_LINES {
        file.diff = v1::DiffState::TooLarge.into();
        return;
    }
    if *stored >= MAX_DIFFS || *budget == 0 {
        file.diff = v1::DiffState::NotStored.into();
        return;
    }
    let no_index = args.contains(&"--no-index");
    let Some(text) = git_bytes(dir, args, no_index).await else {
        file.diff = v1::DiffState::NotStored.into();
        return;
    };
    file.diff_bytes = text.len() as u64;
    if text.len() > DIFF_LIMIT_BYTES {
        file.diff = v1::DiffState::TooLarge.into();
    } else if text.len() > *budget {
        file.diff = v1::DiffState::NotStored.into();
    } else {
        *budget -= text.len();
        *stored += 1;
        file.diff = v1::DiffState::Stored.into();
        file.diff_text = String::from_utf8_lossy(&text).into_owned().into_bytes();
    }
}

/// `git diff --numstat -z` by the file's new path: lines added and removed, and whether it is
/// binary.
fn numstat(output: &str) -> BTreeMap<String, (u32, u32, bool)> {
    let mut found = BTreeMap::new();
    let mut fields = output.split('\0');
    while let Some(entry) = fields.next() {
        let mut parts = entry.trim_start_matches('\n').splitn(3, '\t');
        let (Some(added), Some(removed), Some(path)) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        let path = if path.is_empty() {
            let _old = fields.next();
            fields.next().unwrap_or_default().to_owned()
        } else {
            path.to_owned()
        };
        let binary = added == "-";
        found.insert(
            path,
            (
                added.parse().unwrap_or(0),
                removed.parse().unwrap_or(0),
                binary,
            ),
        );
    }
    found
}

/// The counts of a one-file `--numstat` line.
fn counts(line: &str) -> (u32, u32, bool) {
    let mut parts = line.trim().split('\t');
    let added = parts.next().unwrap_or_default();
    let removed = parts.next().unwrap_or_default();
    (
        added.parse().unwrap_or(0),
        removed.parse().unwrap_or(0),
        added == "-",
    )
}

async fn git_text(dir: &Path, args: &[&str]) -> Option<String> {
    let bytes = git_bytes(dir, args, false).await?;
    let text = String::from_utf8_lossy(&bytes).trim().to_owned();
    (!text.is_empty()).then_some(text)
}

/// Run git in `dir`; its output when it succeeds, or exits with 1 where `one_is_ok` (`git diff
/// --no-index` exits with 1 when the files differ). The checkout's own configuration is the
/// agent's to write, so nothing it names is run: no hooks, no fsmonitor, no external diff and no
/// text conversion; and no missing object is fetched.
async fn git_bytes(dir: &Path, args: &[&str], one_is_ok: bool) -> Option<Vec<u8>> {
    let output = tokio::process::Command::new("git")
        .args(["-c", "core.quotePath=false"])
        .args(["-c", "core.hooksPath=/dev/null"])
        .args(["-c", "core.fsmonitor=false"])
        .args(["-c", "diff.external="])
        .args(args)
        .current_dir(dir)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env_remove("GIT_DIR")
        .env_remove("GIT_INDEX_FILE")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .await
        .ok()?;
    let ok = output.status.success() || (one_is_ok && output.status.code() == Some(1));
    ok.then_some(output.stdout)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::path::Path;

    use gremlet_proto::v1;

    use super::{DIFF_LIMIT_BYTES, DOCUMENT_LIMIT_BYTES, collect};

    fn git(dir: &Path, args: &[&str]) -> String {
        let output = std::process::Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_AUTHOR_NAME", "Lead")
            .env("GIT_AUTHOR_EMAIL", "lead@example.invalid")
            .env("GIT_COMMITTER_NAME", "Lead")
            .env("GIT_COMMITTER_EMAIL", "lead@example.invalid")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    }

    fn spec(base_ref: &str) -> v1::RepositorySpec {
        v1::RepositorySpec {
            url: "https://git.example.invalid/acme/app.git".into(),
            base_ref: base_ref.into(),
            path: "app".into(),
            repository_id: "prr_1".into(),
            ..Default::default()
        }
    }

    fn file<'a>(files: &'a [v1::FileChange], path: &str) -> &'a v1::FileChange {
        files
            .iter()
            .find(|f| f.path == path)
            .unwrap_or_else(|| panic!("{path} is not listed: {files:#?}"))
    }

    /// A checkout on its branch with two commits since the base, one of them pushed, and
    /// staged, unstaged, untracked, ignored, binary and oversized changes left uncommitted.
    #[tokio::test]
    async fn a_checkout_reports_its_branch_commits_files_and_diffs() {
        let dir = tempfile::tempdir().unwrap();
        let origin = dir.path().join("origin.git");
        let seed = dir.path().join("seed");
        std::fs::create_dir_all(&seed).unwrap();
        git(&seed, &["init", "--quiet", "-b", "main"]);
        std::fs::write(seed.join("README.md"), "readme\n").unwrap();
        std::fs::write(seed.join("old.txt"), "moved\nwhole\n").unwrap();
        std::fs::write(seed.join("gone.txt"), "gone\n").unwrap();
        std::fs::write(seed.join(".gitignore"), "target/\n").unwrap();
        git(&seed, &["add", "--all"]);
        git(&seed, &["commit", "--quiet", "-m", "first"]);
        git(
            dir.path(),
            &["clone", "--quiet", "--bare", "seed", "origin.git"],
        );
        let root = dir.path().join("ws");
        std::fs::create_dir_all(&root).unwrap();
        git(
            &root,
            &["clone", "--quiet", &origin.display().to_string(), "app"],
        );
        let app = root.join("app");
        let base = git(&app, &["rev-parse", "HEAD"]);
        git(&app, &["switch", "--quiet", "-c", "gremlet/iss-1"]);
        std::fs::write(app.join("README.md"), "readme\nmore\n").unwrap();
        git(&app, &["mv", "old.txt", "new.txt"]);
        git(&app, &["rm", "--quiet", "gone.txt"]);
        git(&app, &["commit", "--quiet", "-am", "Change the readme"]);
        git(&app, &["push", "--quiet", "origin", "gremlet/iss-1"]);
        let pushed = git(&app, &["rev-parse", "HEAD"]);
        std::fs::write(app.join("added.txt"), "added\n").unwrap();
        git(&app, &["add", "added.txt"]);
        git(&app, &["commit", "--quiet", "-m", "Add a file"]);
        let head = git(&app, &["rev-parse", "HEAD"]);

        std::fs::write(app.join("README.md"), "readme\nmore\nunstaged\n").unwrap();
        std::fs::write(app.join("staged.txt"), "staged\n").unwrap();
        git(&app, &["add", "staged.txt"]);
        std::fs::write(app.join("draft.md"), "# Draft\n").unwrap();
        std::fs::write(app.join("logo.png"), [0u8, 159, 146, 150, 0, 1, 2]).unwrap();
        let line = "x".repeat(99) + "\n";
        std::fs::write(
            app.join("big.txt"),
            line.repeat(DIFF_LIMIT_BYTES / 100 + 10),
        )
        .unwrap();
        std::fs::create_dir_all(app.join("target")).unwrap();
        std::fs::write(app.join("target/out.log"), "built\n").unwrap();
        git(&app, &["config", "diff.external", "/bin/false"]);

        let reported = collect(&root, &[spec("main")]).await;
        assert_eq!(reported.len(), 1, "{reported:#?}");
        let changes = &reported[0];
        assert_eq!(changes.path, "app");
        assert_eq!(changes.repository_id, "prr_1");
        assert_eq!(changes.branch, "gremlet/iss-1");
        assert_eq!(changes.base_ref, "main");
        assert_eq!(changes.base_sha, base);
        assert_eq!(changes.head_sha, head);
        assert_eq!(changes.pushed_sha, pushed);
        let subjects: Vec<&str> = changes.commits.iter().map(|c| c.subject.as_str()).collect();
        assert_eq!(subjects, ["Add a file", "Change the readme"]);
        assert_eq!(changes.commits[0].sha, head);
        assert_eq!(changes.commits[0].author_name, "Lead");
        assert_eq!(changes.commits[0].author_email, "lead@example.invalid");
        assert!(changes.commits[0].authored_at.is_some());
        assert!(!changes.commits_truncated);

        let committed = &changes.committed;
        let readme = file(committed, "README.md");
        assert_eq!(readme.status(), v1::FileStatus::Modified);
        assert_eq!((readme.additions, readme.deletions), (1, 0));
        assert_eq!(readme.diff(), v1::DiffState::Stored);
        let text = String::from_utf8(readme.diff_text.clone()).unwrap();
        assert!(
            text.starts_with("diff --git a/README.md b/README.md"),
            "{text}"
        );
        assert!(text.contains("+more"), "{text}");
        assert_eq!(readme.diff_bytes, text.len() as u64);
        let moved = file(committed, "new.txt");
        assert_eq!(moved.status(), v1::FileStatus::Renamed);
        assert_eq!(moved.old_path, "old.txt");
        assert_eq!(
            file(committed, "gone.txt").status(),
            v1::FileStatus::Deleted
        );
        assert_eq!(file(committed, "added.txt").status(), v1::FileStatus::Added);
        assert_eq!(committed.len(), 4, "{committed:#?}");

        let uncommitted = &changes.uncommitted;
        let readme = file(uncommitted, "README.md");
        assert_eq!(readme.status(), v1::FileStatus::Modified);
        assert!(
            String::from_utf8_lossy(&readme.diff_text).contains("+unstaged"),
            "the external diff the checkout names is not run"
        );
        assert_eq!(
            file(uncommitted, "staged.txt").status(),
            v1::FileStatus::Added
        );
        let draft = file(uncommitted, "draft.md");
        assert_eq!(draft.status(), v1::FileStatus::Untracked);
        assert_eq!((draft.additions, draft.deletions), (1, 0));
        assert!(String::from_utf8_lossy(&draft.diff_text).contains("+# Draft"));
        let logo = file(uncommitted, "logo.png");
        assert!(logo.binary);
        assert_eq!(logo.diff(), v1::DiffState::Binary);
        assert!(logo.diff_text.is_empty());
        let big = file(uncommitted, "big.txt");
        assert_eq!(big.diff(), v1::DiffState::TooLarge);
        assert!(
            big.diff_bytes > DIFF_LIMIT_BYTES as u64,
            "{}",
            big.diff_bytes
        );
        assert!(big.diff_text.is_empty());
        assert!(
            uncommitted.iter().all(|f| !f.path.starts_with("target/")),
            "ignored files are left out: {uncommitted:#?}"
        );
        assert_eq!(uncommitted.len(), 5, "{uncommitted:#?}");
        assert!(!changes.files_truncated);
    }

    /// A copy made outside the mirror has no remote branches: the commit its branch was made at
    /// is the base. A directory that is not a checkout reports nothing.
    #[tokio::test]
    async fn a_copy_without_remote_branches_takes_its_base_from_the_branch() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("ws");
        let app = root.join("app");
        std::fs::create_dir_all(&app).unwrap();
        git(&app, &["init", "--quiet", "-b", "trunk"]);
        std::fs::write(app.join("README.md"), "readme\n").unwrap();
        git(&app, &["add", "--all"]);
        git(&app, &["commit", "--quiet", "-m", "first"]);
        let base = git(&app, &["rev-parse", "HEAD"]);
        git(&app, &["switch", "--quiet", "-c", "gremlet/iss-2"]);
        git(&app, &["branch", "--quiet", "-D", "trunk"]);
        std::fs::write(app.join("README.md"), "changed\n").unwrap();
        git(&app, &["commit", "--quiet", "-am", "Change it"]);
        std::fs::create_dir_all(root.join("notes")).unwrap();
        let other = v1::RepositorySpec {
            path: "notes".into(),
            ..spec("main")
        };

        let reported = collect(&root, &[spec("main"), other]).await;
        assert_eq!(reported.len(), 1, "{reported:#?}");
        let changes = &reported[0];
        assert_eq!(changes.base_sha, base);
        assert_eq!(changes.pushed_sha, "");
        assert_eq!(changes.commits.len(), 1);
        assert_eq!(
            file(&changes.committed, "README.md").status(),
            v1::FileStatus::Modified
        );
        assert!(changes.uncommitted.is_empty());
    }

    /// Document files carry their texts before and after: committed ones at the base and at
    /// HEAD, uncommitted ones at HEAD and in the working tree; other files and documents over
    /// the limit carry none.
    #[tokio::test]
    async fn document_files_carry_their_texts_before_and_after() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("ws");
        let app = root.join("app");
        std::fs::create_dir_all(app.join("docs")).unwrap();
        git(&app, &["init", "--quiet", "-b", "main"]);
        std::fs::write(app.join("docs/plan.md"), "old\n").unwrap();
        std::fs::write(app.join("gone.rst"), "gone\n").unwrap();
        std::fs::write(app.join("main.rs"), "fn main() {}\n").unwrap();
        git(&app, &["add", "--all"]);
        git(&app, &["commit", "--quiet", "-m", "first"]);
        git(&app, &["switch", "--quiet", "-c", "gremlet/iss-2"]);
        std::fs::write(app.join("docs/plan.md"), "new\n").unwrap();
        std::fs::write(app.join("notes.markdown"), "notes\n").unwrap();
        std::fs::write(app.join("main.rs"), "fn main() { run() }\n").unwrap();
        let line = "y".repeat(99) + "\n";
        std::fs::write(
            app.join("huge.md"),
            line.repeat(DOCUMENT_LIMIT_BYTES / 100 + 10),
        )
        .unwrap();
        git(&app, &["rm", "--quiet", "gone.rst"]);
        git(&app, &["add", "--all"]);
        git(&app, &["commit", "--quiet", "-m", "Write the plan"]);
        std::fs::write(app.join("docs/plan.md"), "newer\n").unwrap();
        std::fs::write(app.join("draft.md"), "# Draft\n").unwrap();

        let changes = collect(&root, &[spec("main")]).await;
        let changes = &changes[0];
        let texts = |file: &v1::FileChange| {
            let text = |bytes: &Option<Vec<u8>>| {
                bytes
                    .as_ref()
                    .map(|bytes| String::from_utf8(bytes.clone()).unwrap())
            };
            (text(&file.before_text), text(&file.after_text))
        };
        let some = |text: &str| Some(text.to_owned());

        let committed = &changes.committed;
        assert_eq!(
            texts(file(committed, "docs/plan.md")),
            (some("old\n"), some("new\n"))
        );
        assert_eq!(
            texts(file(committed, "notes.markdown")),
            (None, some("notes\n"))
        );
        assert_eq!(texts(file(committed, "gone.rst")), (some("gone\n"), None));
        assert_eq!(texts(file(committed, "huge.md")), (None, None));
        assert_eq!(texts(file(committed, "main.rs")), (None, None));

        let uncommitted = &changes.uncommitted;
        assert_eq!(
            texts(file(uncommitted, "docs/plan.md")),
            (some("new\n"), some("newer\n"))
        );
        assert_eq!(
            texts(file(uncommitted, "draft.md")),
            (None, some("# Draft\n"))
        );
    }
}
