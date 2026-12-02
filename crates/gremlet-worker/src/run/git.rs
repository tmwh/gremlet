//! git in an attempt's workspace (sections 14.2 and 14.3): the environment that sends git to
//! the worker for a brokered repository's credential, the identity the project chose for
//! commits, and, for a co-authored commit, hooks that add the trailer. Nothing here is written
//! to a checkout's git configuration: the identity and the helper reach git only through the
//! environment of the attempt's processes, and the hooks live in the workspace's run directory.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use async_trait::async_trait;
use gremlet_harness::{
    AccountHome, ChildProcess, IsolationLevel, ProcessSpec, WorkspaceHandle, WorkspacePaths,
    WorkspaceRuntime, WorkspaceSpec,
};
use gremlet_proto::v1;

/// Every hook git runs from a hooks directory. With `core.hooksPath` set, git looks for each of
/// them there only, so the co-author hooks forward every one of them to the repository's own.
pub(crate) const HOOKS: &[&str] = &[
    "applypatch-msg",
    "pre-applypatch",
    "post-applypatch",
    "pre-commit",
    "pre-merge-commit",
    "prepare-commit-msg",
    "commit-msg",
    "post-commit",
    "pre-rebase",
    "post-checkout",
    "post-merge",
    "pre-push",
    "pre-receive",
    "update",
    "proc-receive",
    "post-receive",
    "post-update",
    "reference-transaction",
    "push-to-checkout",
    "pre-auto-gc",
    "post-rewrite",
    "sendemail-validate",
    "fsmonitor-watchman",
    "p4-changelist",
    "p4-prepare-changelist",
    "p4-post-changelist",
    "p4-pre-submit",
    "post-index-change",
];

tokio::task_local! {
    /// The environment of the worker's own git commands while it prepares an attempt's
    /// workspace: the credential helper for its brokered repositories.
    pub(crate) static PREPARE_ENV: BTreeMap<String, String>;
}

/// The command git runs as its credential helper for a brokered repository: the worker's own
/// binary, through the workspace's socket. With `read_only` it asks for a credential that may
/// only fetch.
fn helper(shim: &Path, socket: &Path, read_only: bool) -> String {
    format!(
        "!{} git-credential {}{}",
        shell_quote(&shim.to_string_lossy()),
        shell_quote(&socket.to_string_lossy()),
        if read_only { " --read-only" } else { "" }
    )
}

fn shell_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

/// The scheme, host, and port of each brokered repository's URL, each once.
fn brokered_origins(spec: Option<&v1::WorkspaceSpec>) -> Vec<String> {
    let mut origins: Vec<String> = spec
        .into_iter()
        .flat_map(|spec| &spec.repositories)
        .filter(|repository| repository.brokered)
        .filter_map(|repository| {
            let url = url::Url::parse(&repository.url).ok()?;
            matches!(url.scheme(), "https" | "http").then_some(())?;
            Some(url.origin().ascii_serialization())
        })
        .collect();
    origins.sort();
    origins.dedup();
    origins
}

/// git configuration given through the environment, which git reads after every
/// configuration file, so it is the last word and touches no file.
fn config_env(entries: &[(String, String)]) -> BTreeMap<String, String> {
    let mut env = BTreeMap::new();
    if entries.is_empty() {
        return env;
    }
    env.insert("GIT_CONFIG_COUNT".to_owned(), entries.len().to_string());
    for (n, (key, value)) in entries.iter().enumerate() {
        env.insert(format!("GIT_CONFIG_KEY_{n}"), key.clone());
        env.insert(format!("GIT_CONFIG_VALUE_{n}"), value.clone());
    }
    env
}

/// The credential helper's entries: for each brokered origin, an empty helper first, which drops
/// the helpers of the user's own configuration (a personal worker's keychain), then the worker's,
/// asked with the repository's path.
fn credential_entries(
    spec: Option<&v1::WorkspaceSpec>,
    shim: &Path,
    socket: &Path,
    read_only: bool,
) -> Vec<(String, String)> {
    let mut entries = Vec::new();
    for origin in brokered_origins(spec) {
        entries.push((format!("credential.{origin}.helper"), String::new()));
        entries.push((
            format!("credential.{origin}.helper"),
            helper(shim, socket, read_only),
        ));
        entries.push((
            format!("credential.{origin}.useHttpPath"),
            "true".to_owned(),
        ));
    }
    entries
}

/// The environment of the worker's own git commands that prepare a workspace: the credential
/// helper only.
pub(crate) fn prepare_env(
    spec: Option<&v1::WorkspaceSpec>,
    shim: &Path,
    socket: &Path,
) -> BTreeMap<String, String> {
    config_env(&credential_entries(spec, shim, socket, false))
}

/// The environment of the worker's own git commands that read the mirror of `repository` for
/// the repository tools (section 20.8): for a brokered repository, the credential helper asking
/// for a credential that may only fetch.
pub(crate) fn read_env(
    repository: &v1::RepositorySpec,
    shim: &Path,
    socket: &Path,
) -> BTreeMap<String, String> {
    let spec = v1::WorkspaceSpec {
        repositories: vec![repository.clone()],
        ..v1::WorkspaceSpec::default()
    };
    config_env(&credential_entries(Some(&spec), shim, socket, true))
}

/// The environment an attempt's processes get for git: the credential helper, the commit
/// identity, and for a co-authored commit the hooks in `hooks`, which this writes. Without an
/// identity from the platform, git's own configuration names the author.
pub(crate) fn attempt_env(
    assign: &v1::Assign,
    shim: &Path,
    socket: &Path,
    hooks: &Path,
) -> std::io::Result<BTreeMap<String, String>> {
    let mut entries = credential_entries(assign.workspace.as_ref(), shim, socket, false);
    let identity = assign
        .git_identity
        .as_ref()
        .filter(|i| !i.author_email.is_empty());
    if let Some(identity) = identity
        && !identity.co_author_email.is_empty()
    {
        write_hooks(hooks, &identity.co_author_name, &identity.co_author_email)?;
        entries.push((
            "core.hooksPath".to_owned(),
            hooks.to_string_lossy().into_owned(),
        ));
    }
    let mut env = config_env(&entries);
    if let Some(identity) = identity {
        for who in ["AUTHOR", "COMMITTER"] {
            env.insert(format!("GIT_{who}_NAME"), identity.author_name.clone());
            env.insert(format!("GIT_{who}_EMAIL"), identity.author_email.clone());
        }
    }
    Ok(env)
}

/// One script per hook in `dir`: each runs the repository's own hook of that name, where the
/// repository's configuration puts it (its `core.hooksPath`, else the hooks directory of its
/// git directory), with the same arguments and standard input, and exits with its status.
/// `prepare-commit-msg` then adds the co-author's trailer once.
fn write_hooks(dir: &Path, name: &str, email: &str) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::create_dir_all(dir)?;
    let trailer = shell_quote(&format!(
        "Co-authored-by: {} <{}>",
        name.replace(['\n', '\r', '<', '>'], " "),
        email.replace(['\n', '\r', '<', '>', ' '], "")
    ));
    for hook in HOOKS {
        let after = if *hook == "prepare-commit-msg" {
            format!(
                "git interpret-trailers --in-place --if-exists addIfDifferent --trailer {trailer} \"$1\"\n"
            )
        } else {
            String::new()
        };
        let script = format!(
            "#!/bin/sh\n\
             # Gremlet: runs this repository's own {hook} hook (architecture section 14.3).\n\
             own=$(GIT_CONFIG_COUNT=0 git config --type=path --get core.hooksPath)\n\
             [ -n \"$own\" ] || own=\"$(git rev-parse --path-format=absolute --git-common-dir)/hooks\"\n\
             if [ -x \"$own/{hook}\" ]; then\n\
             \x20 \"$own/{hook}\" \"$@\" || exit $?\n\
             fi\n\
             {after}"
        );
        let path = dir.join(hook);
        std::fs::write(&path, script)?;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))?;
    }
    Ok(())
}

/// A runtime whose processes get `env` besides what each asks for; what a process asks for
/// itself wins.
pub(crate) struct WithEnv {
    pub inner: Arc<dyn WorkspaceRuntime>,
    pub env: BTreeMap<String, String>,
}

#[async_trait]
impl WorkspaceRuntime for WithEnv {
    async fn ensure(&self, spec: &WorkspaceSpec) -> gremlet_harness::Result<WorkspaceHandle> {
        self.inner.ensure(spec).await
    }

    async fn spawn(
        &self,
        ws: &WorkspaceHandle,
        mut cmd: ProcessSpec,
    ) -> gremlet_harness::Result<Box<dyn ChildProcess>> {
        for (key, value) in &self.env {
            cmd.env.entry(key.clone()).or_insert_with(|| value.clone());
        }
        self.inner.spawn(ws, cmd).await
    }

    fn paths(&self, ws: &WorkspaceHandle) -> WorkspacePaths {
        self.inner.paths(ws)
    }

    async fn suspend(&self, ws: &WorkspaceHandle) -> gremlet_harness::Result<()> {
        self.inner.suspend(ws).await
    }

    async fn destroy(&self, ws: &WorkspaceHandle) -> gremlet_harness::Result<()> {
        self.inner.destroy(ws).await
    }

    fn isolation(&self) -> IsolationLevel {
        self.inner.isolation()
    }

    fn for_attempt(
        self: Arc<Self>,
        home: &AccountHome,
        login_files: &[&str],
    ) -> Option<Arc<dyn WorkspaceRuntime>> {
        let inner = self.inner.clone().for_attempt(home, login_files)?;
        Some(Arc::new(Self {
            inner,
            env: self.env.clone(),
        }))
    }

    fn shell(&self, ws: &WorkspaceHandle, dir: &Path) -> Option<ProcessSpec> {
        self.inner.shell(ws, dir)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::path::Path;
    use std::process::{Command, Output};

    use gremlet_proto::v1;

    use super::{HOOKS, attempt_env};

    fn assign(co_author: bool) -> v1::Assign {
        v1::Assign {
            workspace: Some(v1::WorkspaceSpec {
                repositories: vec![
                    v1::RepositorySpec {
                        url: "https://github.com/acme/app.git".into(),
                        brokered: true,
                        ..Default::default()
                    },
                    v1::RepositorySpec {
                        url: "https://github.com/acme/site.git".into(),
                        brokered: true,
                        ..Default::default()
                    },
                    v1::RepositorySpec {
                        url: "https://git.example.com/acme/tools.git".into(),
                        ..Default::default()
                    },
                ],
                ..Default::default()
            }),
            git_identity: Some(v1::GitIdentity {
                author_name: "Pip".into(),
                author_email: "pip@agents.noreply.gremlet.example.com".into(),
                co_author_name: if co_author {
                    "Mia Member".into()
                } else {
                    String::new()
                },
                co_author_email: if co_author {
                    "mia@example.com".into()
                } else {
                    String::new()
                },
            }),
            ..Default::default()
        }
    }

    #[test]
    fn us_04_2_git_gets_the_broker_for_brokered_hosts_and_the_identity_only_through_its_environment()
     {
        let dir = tempfile::tempdir().unwrap();
        let hooks = dir.path().join("hooks");
        let env = attempt_env(
            &assign(false),
            Path::new("/opt/gremlet bin/gremlet"),
            Path::new("/w/t/abc.sock"),
            &hooks,
        )
        .unwrap();
        let helper = "!'/opt/gremlet bin/gremlet' git-credential '/w/t/abc.sock'";
        let expected: Vec<(&str, &str)> = vec![
            ("GIT_AUTHOR_EMAIL", "pip@agents.noreply.gremlet.example.com"),
            ("GIT_AUTHOR_NAME", "Pip"),
            (
                "GIT_COMMITTER_EMAIL",
                "pip@agents.noreply.gremlet.example.com",
            ),
            ("GIT_COMMITTER_NAME", "Pip"),
            ("GIT_CONFIG_COUNT", "3"),
            ("GIT_CONFIG_KEY_0", "credential.https://github.com.helper"),
            ("GIT_CONFIG_KEY_1", "credential.https://github.com.helper"),
            (
                "GIT_CONFIG_KEY_2",
                "credential.https://github.com.useHttpPath",
            ),
            ("GIT_CONFIG_VALUE_0", ""),
            ("GIT_CONFIG_VALUE_1", helper),
            ("GIT_CONFIG_VALUE_2", "true"),
        ];
        let got: Vec<(&str, &str)> = env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        assert_eq!(got, expected);
        assert!(!hooks.exists(), "hooks are written only for a co-author");

        let none = attempt_env(
            &v1::Assign::default(),
            Path::new("/g"),
            Path::new("/s"),
            &hooks,
        )
        .unwrap();
        assert!(none.is_empty(), "{none:?}");
    }

    fn git(dir: &Path, home: &Path, env: &[(String, String)], args: &[&str]) -> Output {
        Command::new("git")
            .args(args)
            .current_dir(dir)
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("HOME", home)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .envs(env.iter().map(|(k, v)| (k, v)))
            .output()
            .unwrap()
    }

    fn ok(output: Output) -> String {
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    fn hook(path: &Path, body: &str) {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// The co-author's trailer comes from hooks of the worker's own, set through the
    /// environment; the repository's hooks under its own \`core.hooksPath\` still run with
    /// their arguments and input, and still refuse a commit or a push.
    #[test]
    fn us_15_a_co_authored_commit_keeps_the_repository_s_own_hooks() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let remote = dir.path().join("remote.git");
        let repo = dir.path().join("repo");
        let log = dir.path().join("hooks.log");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(&repo).unwrap();
        let plain: Vec<(String, String)> = Vec::new();
        ok(git(
            dir.path(),
            &home,
            &plain,
            &["init", "--quiet", "--bare", "remote.git"],
        ));
        ok(git(
            &repo,
            &home,
            &plain,
            &["init", "--quiet", "--initial-branch=main"],
        ));
        ok(git(
            &repo,
            &home,
            &plain,
            &["config", "user.name", "Mia Member"],
        ));
        ok(git(
            &repo,
            &home,
            &plain,
            &["config", "user.email", "mia@example.com"],
        ));
        ok(git(
            &repo,
            &home,
            &plain,
            &["config", "core.hooksPath", ".githooks"],
        ));
        ok(git(
            &repo,
            &home,
            &plain,
            &["remote", "add", "origin", remote.to_str().unwrap()],
        ));
        let log_path = log.display();
        hook(
            &repo.join(".githooks/pre-commit"),
            &format!(
                "echo pre-commit >> '{log_path}'\nif git diff --cached --name-only | grep -q forbidden; then echo 'no forbidden files' >&2; exit 7; fi"
            ),
        );
        hook(
            &repo.join(".githooks/prepare-commit-msg"),
            &format!(
                "echo \"prepare-commit-msg $2\" >> '{log_path}'\necho 'Checked-by: repo hook' >> \"$1\""
            ),
        );
        hook(
            &repo.join(".githooks/pre-push"),
            &format!(
                "echo \"pre-push $1\" >> '{log_path}'\nwhile read local_ref local_sha remote_ref remote_sha; do\n  case \"$remote_ref\" in refs/heads/protected) echo 'protected' >&2; exit 9;; esac\ndone"
            ),
        );
        hook(
            &repo.join(".git/hooks/pre-commit"),
            "echo 'the repository uses .githooks' >&2; exit 1",
        );
        let config_before = ok(git(&repo, &home, &plain, &["config", "--local", "--list"]));

        let env: Vec<(String, String)> = attempt_env(
            &assign(true),
            Path::new("/unused/gremlet"),
            Path::new("/unused.sock"),
            &dir.path().join("run/git-hooks"),
        )
        .unwrap()
        .into_iter()
        .collect();
        for name in HOOKS {
            assert!(
                dir.path().join("run/git-hooks").join(name).is_file(),
                "{name}"
            );
        }

        std::fs::write(repo.join("notes.txt"), "hello\n").unwrap();
        ok(git(&repo, &home, &env, &["add", "notes.txt"]));
        ok(git(
            &repo,
            &home,
            &env,
            &["commit", "--quiet", "-m", "Add notes"],
        ));
        let message = ok(git(
            &repo,
            &home,
            &env,
            &["log", "-1", "--format=%an <%ae>|%cn|%B"],
        ));
        assert!(
            message.starts_with("Pip <pip@agents.noreply.gremlet.example.com>|Pip|Add notes"),
            "{message}"
        );
        assert!(message.contains("Checked-by: repo hook"), "{message}");
        assert_eq!(
            message
                .matches("Co-authored-by: Mia Member <mia@example.com>")
                .count(),
            1,
            "{message}"
        );
        ok(git(
            &repo,
            &home,
            &env,
            &["commit", "--quiet", "--amend", "--no-edit"],
        ));
        let amended = ok(git(&repo, &home, &env, &["log", "-1", "--format=%B"]));
        assert_eq!(amended.matches("Co-authored-by:").count(), 1, "{amended}");

        std::fs::write(repo.join("forbidden.txt"), "x\n").unwrap();
        ok(git(&repo, &home, &env, &["add", "forbidden.txt"]));
        let refused = git(&repo, &home, &env, &["commit", "--quiet", "-m", "Sneak"]);
        assert!(!refused.status.success());
        assert!(String::from_utf8_lossy(&refused.stderr).contains("no forbidden files"));
        ok(git(&repo, &home, &env, &["reset", "--quiet", "--hard"]));

        ok(git(
            &repo,
            &home,
            &env,
            &["push", "--quiet", "origin", "main"],
        ));
        let refused = git(
            &repo,
            &home,
            &env,
            &["push", "--quiet", "origin", "main:protected"],
        );
        assert!(!refused.status.success());
        assert!(String::from_utf8_lossy(&refused.stderr).contains("protected"));
        let pushed = ok(git(&remote, &home, &plain, &["branch", "--list"]));
        assert!(
            pushed.contains("main") && !pushed.contains("protected"),
            "{pushed}"
        );

        let logged = std::fs::read_to_string(&log).unwrap();
        assert_eq!(
            logged.lines().collect::<Vec<_>>(),
            [
                "pre-commit",
                "prepare-commit-msg message",
                "pre-commit",
                "prepare-commit-msg commit",
                "pre-commit",
                "pre-push origin",
                "pre-push origin",
            ]
        );
        let config_after = ok(git(&repo, &home, &plain, &["config", "--local", "--list"]));
        assert_eq!(
            config_before, config_after,
            "the checkout's configuration is untouched"
        );

        let alone = ok(git(&repo, &home, &plain, &["log", "-1", "--format=%an"]));
        assert_eq!(alone.trim(), "Pip", "the commit is the agent's");
        std::fs::write(repo.join("mine.txt"), "x\n").unwrap();
        ok(git(&repo, &home, &plain, &["add", "mine.txt"]));
        ok(git(
            &repo,
            &home,
            &plain,
            &["commit", "--quiet", "-m", "Mine"],
        ));
        let mine = ok(git(&repo, &home, &plain, &["log", "-1", "--format=%an|%B"]));
        assert!(
            mine.starts_with("Mia Member|Mine") && !mine.contains("Co-authored-by"),
            "{mine}"
        );
    }

    /// Without a \`core.hooksPath\` of its own, the repository's hooks are those of its git
    /// directory, which still run.
    #[test]
    fn us_15_a_repository_without_a_hooks_path_keeps_its_git_directory_s_hooks() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let repo = dir.path().join("repo");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(&repo).unwrap();
        let plain: Vec<(String, String)> = Vec::new();
        ok(git(
            &repo,
            &home,
            &plain,
            &["init", "--quiet", "--initial-branch=main"],
        ));
        hook(
            &repo.join(".git/hooks/commit-msg"),
            "grep -q WIP \"$1\" && { echo 'no WIP commits' >&2; exit 3; }; exit 0",
        );
        let env: Vec<(String, String)> = attempt_env(
            &assign(true),
            Path::new("/unused/gremlet"),
            Path::new("/unused.sock"),
            &dir.path().join("run/git-hooks"),
        )
        .unwrap()
        .into_iter()
        .collect();
        let refused = git(
            &repo,
            &home,
            &env,
            &["commit", "--quiet", "--allow-empty", "-m", "WIP"],
        );
        assert!(!refused.status.success());
        assert!(String::from_utf8_lossy(&refused.stderr).contains("no WIP commits"));
        ok(git(
            &repo,
            &home,
            &env,
            &["commit", "--quiet", "--allow-empty", "-m", "Ready"],
        ));
        let message = ok(git(&repo, &home, &env, &["log", "-1", "--format=%B"]));
        assert!(
            message.contains("Co-authored-by: Mia Member <mia@example.com>"),
            "{message}"
        );
    }
}
