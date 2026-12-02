//! The launch of one run attempt: the files the adapter writes into the run directory and the
//! command line (sections 3.2, 3.5, 3.7, 3.8). Only bounded values go on the command line; the
//! roster, the instructions, the settings, and the MCP configuration are files.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use gremlet_harness::confine::confine;
use gremlet_harness::{
    Credential, Error, IsolationLevel, NativeFiles, ProcessSpec, Result, RunCx, SessionCx,
    described_with_disciplines, instructed_with_disciplines,
};
use serde_json::{Map, Value, json};

/// Claude Code's config root, when it is not the default `~/.claude`.
pub(crate) const CONFIG_DIR_ENV: &str = "CLAUDE_CONFIG_DIR";

/// The standard config root of the worker's user (D70).
pub(crate) fn standard_root() -> Option<PathBuf> {
    gremlet_harness::standard_root(CONFIG_DIR_ENV, ".claude")
}

/// The environment of every Claude Code process the adapter starts with this config root. The
/// default root is passed by leaving `CLAUDE_CONFIG_DIR` unset: on macOS the login's Keychain
/// item is named after the variable's value, so the user's own login is found only without it.
/// Auto-memory is off, so that a run keeps no notes of its own in the shared root.
pub(crate) fn home_env(cx_home: &Path, credential: &Credential) -> BTreeMap<String, String> {
    let mut env = BTreeMap::from([
        ("DISABLE_AUTOUPDATER".to_string(), "1".to_string()),
        (
            "CLAUDE_AGENT_SDK_DISABLE_BUILTIN_AGENTS".to_string(),
            "1".to_string(),
        ),
        (
            "CLAUDE_CODE_DISABLE_AUTO_MEMORY".to_string(),
            "1".to_string(),
        ),
    ]);
    if !is_default_root(cx_home) {
        env.insert(CONFIG_DIR_ENV.into(), cx_home.display().to_string());
    }
    if let Credential::ApiKey { key, .. } = credential {
        env.insert("ANTHROPIC_API_KEY".into(), key.expose().to_string());
    }
    env
}

/// Whether `dir` is the default config root, `~/.claude`.
fn is_default_root(dir: &Path) -> bool {
    std::env::var_os("HOME").is_some_and(|home| PathBuf::from(home).join(".claude") == dir)
}

/// The project directory Claude Code keeps the session in. In a root passed by
/// `CLAUDE_CONFIG_DIR` it is named by Gremlet's session key (`CLAUDE_CODE_PROJECT_DIR_NAME`), so
/// that a moved workspace keeps its sessions. Claude Code ignores that name without
/// `CLAUDE_CONFIG_DIR`, so in the default root it is the working directory with every character
/// but a letter or a digit replaced by `-`, as Claude Code names it. Claude Code names it from
/// the directory it runs in with every link resolved, so a workspace root behind a link (`/var`
/// on macOS is `/private/var`) is resolved the same way; in a container the root is the
/// container's path and is taken as it is.
pub(crate) fn project_dir(cx: &SessionCx) -> PathBuf {
    let projects = cx.account_home.dir.join("projects");
    if !is_default_root(&cx.account_home.dir) {
        return projects.join(&cx.session_key);
    }
    let root = if cx.runtime.isolation() == IsolationLevel::Container {
        cx.workspace_root.clone()
    } else {
        std::fs::canonicalize(&cx.workspace_root).unwrap_or_else(|_| cx.workspace_root.clone())
    };
    projects.join(
        root.display()
            .to_string()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect::<String>(),
    )
}

/// Every instruction file Claude Code would read from above the workspace root, and the config
/// root's own: none of them is the project's, so none reaches a session.
fn outside_instructions(cx: &RunCx) -> Vec<String> {
    let mut patterns: Vec<String> = cx
        .session
        .workspace_root
        .ancestors()
        .skip(1)
        .flat_map(|dir| {
            [
                "CLAUDE.md",
                "CLAUDE.local.md",
                ".claude/CLAUDE.md",
                ".claude/rules/**",
            ]
            .map(|file| dir.join(file).display().to_string())
        })
        .collect();
    let root = &cx.session.account_home.dir;
    patterns.extend(["CLAUDE.md", "rules/**"].map(|file| root.join(file).display().to_string()));
    patterns
}

pub(crate) struct Launch {
    pub spec: ProcessSpec,
    pub session_id: String,
}

fn write(dir: &Path, name: &str, contents: &[u8]) -> Result<String> {
    let path = dir.join(name);
    std::fs::write(&path, contents).map_err(|source| Error::Io {
        context: format!("write {}", path.display()),
        source,
    })?;
    Ok(path.display().to_string())
}

/// The roster as Claude Code's agent definitions (section 3.5). Every subagent runs in the
/// background: one the lead runs in the foreground streams none of its messages or usage.
pub(crate) fn agents(cx: &RunCx) -> Value {
    let hide_all = cx.context.native_files == NativeFiles::Hide;
    let mut agents = Map::new();
    for agent in &cx.team.roster {
        let mut def = json!({
            "description": described_with_disciplines(&agent.description, &cx.team.disciplines),
            "prompt": instructed_with_disciplines(&agent.instructions, &cx.team.disciplines),
            "background": true,
        });
        if let Some(model) = &agent.model {
            def["model"] = json!(model);
        }
        if let Some(effort) = &agent.effort {
            def["effort"] = json!(effort);
        }
        if let Some(tools) = &agent.tools {
            def["tools"] = json!(tools);
        }
        if hide_all || cx.context.hide_native_for.contains(&agent.handle) {
            def["omitClaudeMd"] = json!(true);
        }
        agents.insert(agent.handle.clone(), def);
    }
    Value::Object(agents)
}

/// The file the `SessionStart` hook of a compaction prints: the standing context to add right
/// after each compaction (D69). Claude Code keeps the appended system prompt through a
/// compaction (spike S14), so the restore text alone goes again.
const RESTORE_FILE: &str = "context-restore.json";

/// The per-run settings file: native instruction files excluded when they are hidden, Claude
/// Code's own sandbox off when the run is confined from outside (section 7.7), and the hook that
/// delivers the standing context again after a compaction (D69).
pub(crate) fn settings(cx: &RunCx) -> Value {
    let mut settings = Map::new();
    let excludes = match cx.context.native_files {
        NativeFiles::Hide => vec!["**".to_string()],
        NativeFiles::Admit => outside_instructions(cx),
    };
    settings.insert("claudeMdExcludes".into(), json!(excludes));
    if cx.confinement.is_some() {
        settings.insert("sandbox".into(), json!({"enabled": false}));
    }
    if cx.context.compaction.restore.is_some() {
        let file = cx.run_dir.join(RESTORE_FILE).display().to_string();
        let command = format!("cat '{}'", file.replace('\'', "'\\''"));
        settings.insert(
            "hooks".into(),
            json!({"SessionStart": [{"matcher": "compact", "hooks": [{"type": "command", "command": command}]}]}),
        );
    }
    Value::Object(settings)
}

pub(crate) fn mcp_config(cx: &RunCx) -> Value {
    let servers: Map<String, Value> = cx
        .mcp_servers
        .iter()
        .map(|s| {
            (
                s.key.clone(),
                json!({"type": "stdio", "command": s.command, "args": s.args}),
            )
        })
        .collect();
    json!({ "mcpServers": servers })
}

/// Writes the run's files and returns the command that starts (or resumes) the session. A new
/// session gets its id from the adapter (`--session-id`), so the id is known before the first
/// line arrives.
pub(crate) fn launch(
    program: &Path,
    cx: &RunCx,
    new_session_id: impl FnOnce() -> String,
) -> Result<Launch> {
    std::fs::create_dir_all(&cx.run_dir).map_err(|source| Error::Io {
        context: format!("create {}", cx.run_dir.display()),
        source,
    })?;
    let dir = &cx.run_dir;
    let system = write(
        dir,
        "append-system-prompt.md",
        cx.team.lead.instructions.as_bytes(),
    )?;
    let agents = write(dir, "agents.json", &serde_json::to_vec_pretty(&agents(cx))?)?;
    let settings = write(
        dir,
        "settings.json",
        &serde_json::to_vec_pretty(&settings(cx))?,
    )?;
    if let Some(restore) = &cx.context.compaction.restore {
        let (text, _) = restore.delivery(None);
        let hook = json!({"hookSpecificOutput": {"hookEventName": "SessionStart", "additionalContext": text}});
        write(dir, RESTORE_FILE, &serde_json::to_vec(&hook)?)?;
    }
    let sources = match cx.context.native_files {
        NativeFiles::Admit => "project,local",
        NativeFiles::Hide => "",
    };
    let mut args: Vec<String> = [
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--include-partial-messages",
        "--replay-user-messages",
        "--strict-mcp-config",
        "--system-prompt-snapshot",
        "off",
        "--permission-mode",
        "default",
        "--permission-prompt-tool",
        "stdio",
        "--setting-sources",
        sources,
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    args.extend(["--settings".into(), settings]);
    args.extend(["--model".into(), cx.team.lead.model.clone()]);
    if let Some(effort) = &cx.team.lead.effort {
        args.extend(["--effort".into(), effort.clone()]);
    }
    args.extend(["--append-system-prompt-file".into(), system]);
    args.extend(["--agents".into(), agents]);
    if !cx.mcp_servers.is_empty() {
        let mcp = write(
            dir,
            "mcp.json",
            &serde_json::to_vec_pretty(&mcp_config(cx))?,
        )?;
        args.extend(["--mcp-config".into(), mcp, "--allowedTools".into()]);
        args.push(
            cx.mcp_servers
                .iter()
                .map(|s| format!("mcp__{}", s.key))
                .collect::<Vec<_>>()
                .join(","),
        );
    }
    let session = &cx.session;
    let session_id = match &session.harness_session_id {
        Some(id) => {
            args.extend(["--resume".into(), id.clone()]);
            id.clone()
        }
        None => {
            let id = new_session_id();
            args.extend(["--session-id".into(), id.clone()]);
            id
        }
    };
    let mut env = home_env(&session.account_home.dir, &session.account_home.credential);
    if env.contains_key(CONFIG_DIR_ENV) {
        env.insert(
            "CLAUDE_CODE_PROJECT_DIR_NAME".into(),
            session.session_key.clone(),
        );
    }
    if let Some(tokens) = cx.context.compaction.threshold_tokens {
        env.insert("CLAUDE_CODE_AUTO_COMPACT_WINDOW".into(), tokens.to_string());
    }
    let spec = confine(
        ProcessSpec {
            program: program.to_path_buf(),
            args,
            env,
            cwd: Some(session.workspace_root.clone()),
        },
        cx.confinement.as_deref(),
    )?;
    Ok(Launch { spec, session_id })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use gremlet_harness::confine::Confinement;
    use gremlet_harness::host::HostRuntime;
    use gremlet_harness::{
        AccountHome, CompactionSpec, ContextRestore, ContextSpec, LeadAgent, McpServer,
        RosterAgent, TeamSnapshot, WorkspaceHandle,
    };

    use super::*;

    struct Recording(Vec<PathBuf>, PathBuf);

    impl Confinement for Recording {
        fn read_only(&self) -> &[PathBuf] {
            &self.0
        }
        fn scratch(&self) -> &Path {
            &self.1
        }
        fn wrap(&self, spec: ProcessSpec) -> Result<ProcessSpec> {
            let mut args = vec![spec.program.display().to_string()];
            args.extend(spec.args);
            Ok(ProcessSpec {
                program: PathBuf::from("/usr/bin/confined"),
                args,
                ..spec
            })
        }
    }

    const LONG: &str = "Follow the project's rules. ";

    fn cx(dir: &Path, resume: Option<&str>, context: ContextSpec) -> RunCx {
        RunCx {
            session: SessionCx {
                runtime: Arc::new(HostRuntime::new(dir, Default::default())),
                workspace: WorkspaceHandle { key: "w".into() },
                workspace_root: dir.join("ws/w"),
                account_home: AccountHome {
                    label: "sub".into(),
                    dir: dir.join("home"),
                    credential: Credential::Subscription {
                        provider: "anthropic".into(),
                    },
                },
                meta_dir: dir.join("meta"),
                session_key: "issue-7".into(),
                harness_session_id: resume.map(str::to_string),
            },
            run_dir: dir.join("meta/runs/1"),
            team: TeamSnapshot {
                lead: LeadAgent {
                    instructions: LONG.repeat(500),
                    model: "haiku".into(),
                    effort: Some("low".into()),
                },
                roster: vec![
                    RosterAgent {
                        handle: "g-scout".into(),
                        description: "Scout.".into(),
                        instructions: "You are g-scout.".into(),
                        model: Some("haiku".into()),
                        effort: None,
                        tools: Some(vec!["Read".into()]),
                    },
                    RosterAgent {
                        handle: "g-scribe".into(),
                        description: "Scribe.".into(),
                        instructions: "You are g-scribe.".into(),
                        model: None,
                        effort: Some("high".into()),
                        tools: None,
                    },
                ],
                disciplines: vec!["engineering".to_owned()],
            },
            mcp_servers: vec![McpServer {
                key: "gremlet".into(),
                command: PathBuf::from("/opt/gremlet"),
                args: vec!["mcp-shim".into()],
            }],
            context,
            confinement: None,
        }
    }

    fn flag<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
        args.iter()
            .position(|a| a == name)
            .and_then(|i| args.get(i + 1))
            .map(String::as_str)
    }

    #[test]
    fn a_new_session_asks_for_every_tool_and_keeps_long_text_off_the_command_line() {
        let dir = tempfile::tempdir().unwrap();
        let cx = cx(dir.path(), None, ContextSpec::default());
        let launch = launch(Path::new("/opt/claude/2.1.286"), &cx, || "id-1".into()).unwrap();
        let args = &launch.spec.args;
        assert_eq!(launch.session_id, "id-1");
        assert_eq!(flag(args, "--session-id"), Some("id-1"));
        assert_eq!(flag(args, "--permission-mode"), Some("default"));
        assert_eq!(flag(args, "--permission-prompt-tool"), Some("stdio"));
        assert_eq!(flag(args, "--system-prompt-snapshot"), Some("off"));
        assert_eq!(flag(args, "--setting-sources"), Some("project,local"));
        assert_eq!(flag(args, "--model"), Some("haiku"));
        assert_eq!(flag(args, "--effort"), Some("low"));
        assert_eq!(flag(args, "--allowedTools"), Some("mcp__gremlet"));
        assert!(args.contains(&"--strict-mcp-config".to_string()));
        assert!(
            args.iter().all(|a| !a.contains(LONG)),
            "instructions on the command line"
        );
        let system =
            std::fs::read_to_string(flag(args, "--append-system-prompt-file").unwrap()).unwrap();
        assert!(system.starts_with(LONG));
        let agents: Value =
            serde_json::from_slice(&std::fs::read(flag(args, "--agents").unwrap()).unwrap())
                .unwrap();
        assert_eq!(agents["g-scout"]["background"], true);
        assert_eq!(agents["g-scout"]["tools"], json!(["Read"]));
        assert_eq!(agents["g-scribe"]["effort"], "high");
        assert!(agents["g-scout"].get("omitClaudeMd").is_none());
        let mcp: Value =
            serde_json::from_slice(&std::fs::read(flag(args, "--mcp-config").unwrap()).unwrap())
                .unwrap();
        assert_eq!(mcp["mcpServers"]["gremlet"]["command"], "/opt/gremlet");
        let env = &launch.spec.env;
        assert_eq!(
            env[CONFIG_DIR_ENV],
            dir.path().join("home").display().to_string()
        );
        assert_eq!(env["CLAUDE_CODE_PROJECT_DIR_NAME"], "issue-7");
        assert_eq!(env["DISABLE_AUTOUPDATER"], "1");
        assert!(!env.contains_key("ANTHROPIC_API_KEY"));
        assert_eq!(
            launch.spec.cwd.as_deref(),
            Some(dir.path().join("ws/w").as_path())
        );
    }

    #[test]
    fn a_resume_passes_the_id_and_hidden_native_files_are_excluded() {
        let dir = tempfile::tempdir().unwrap();
        let context = ContextSpec {
            native_files: NativeFiles::Hide,
            ..Default::default()
        };
        let launch = launch(
            Path::new("/opt/claude"),
            &cx(dir.path(), Some("id-9"), context),
            || unreachable!(),
        )
        .unwrap();
        let args = &launch.spec.args;
        assert_eq!(flag(args, "--resume"), Some("id-9"));
        assert!(flag(args, "--session-id").is_none());
        assert_eq!(flag(args, "--setting-sources"), Some(""));
        let settings: Value =
            serde_json::from_slice(&std::fs::read(flag(args, "--settings").unwrap()).unwrap())
                .unwrap();
        assert_eq!(settings["claudeMdExcludes"], json!(["**"]));
        let agents: Value =
            serde_json::from_slice(&std::fs::read(flag(args, "--agents").unwrap()).unwrap())
                .unwrap();
        assert_eq!(agents["g-scout"]["omitClaudeMd"], true);
    }

    /// D69 (spike S14): the team's threshold is Claude Code's auto-compact window, and a hook
    /// prints the restore text after each compaction; the appended system prompt is kept, so the
    /// always text is not repeated.
    #[test]
    fn a_compaction_threshold_and_the_restore_hook_are_per_run() {
        let dir = tempfile::tempdir().unwrap();
        let context = ContextSpec {
            compaction: CompactionSpec {
                threshold_tokens: Some(120_000),
                restore: Some(ContextRestore {
                    hash: "ab12".into(),
                    text: "Read the plan and the memory.".into(),
                }),
            },
            ..Default::default()
        };
        let cx = cx(dir.path(), None, context);
        let launch = launch(Path::new("/opt/claude"), &cx, || "id".into()).unwrap();
        assert_eq!(launch.spec.env["CLAUDE_CODE_AUTO_COMPACT_WINDOW"], "120000");
        let settings: Value = serde_json::from_slice(
            &std::fs::read(flag(&launch.spec.args, "--settings").unwrap()).unwrap(),
        )
        .unwrap();
        let hook = &settings["hooks"]["SessionStart"][0];
        assert_eq!(hook["matcher"], "compact");
        let file = cx.run_dir.join(RESTORE_FILE);
        assert_eq!(
            hook["hooks"][0]["command"],
            format!("cat '{}'", file.display())
        );
        let printed: Value = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
        assert_eq!(
            printed["hookSpecificOutput"]["additionalContext"],
            "Read the plan and the memory."
        );
        let plain = launch_plain(dir.path());
        assert!(!plain.env.contains_key("CLAUDE_CODE_AUTO_COMPACT_WINDOW"));
    }

    fn launch_plain(dir: &Path) -> ProcessSpec {
        let cx = cx(&dir.join("plain"), None, ContextSpec::default());
        let launch = launch(Path::new("/opt/claude"), &cx, || "id".into()).unwrap();
        let settings: Value = serde_json::from_slice(
            &std::fs::read(flag(&launch.spec.args, "--settings").unwrap()).unwrap(),
        )
        .unwrap();
        assert!(settings.get("hooks").is_none());
        launch.spec
    }

    #[test]
    fn every_agent_definition_carries_the_team_s_disciplines() {
        let dir = tempfile::tempdir().unwrap();
        let agents = agents(&cx(dir.path(), None, ContextSpec::default()));
        for handle in ["g-scout", "g-scribe"] {
            assert_eq!(
                agents[handle]["description"],
                format!(
                    "{} Disciplines: engineering.",
                    if handle == "g-scout" {
                        "Scout."
                    } else {
                        "Scribe."
                    }
                ),
                "{handle}: {agents}"
            );
            assert!(
                agents[handle]["prompt"]
                    .as_str()
                    .is_some_and(|prompt| prompt.starts_with("Disciplines: engineering.\n\n")),
                "{handle}: {agents}"
            );
        }
    }

    #[test]
    fn native_files_can_be_hidden_from_one_subagent() {
        let dir = tempfile::tempdir().unwrap();
        let context = ContextSpec {
            hide_native_for: vec!["g-scribe".into()],
            ..Default::default()
        };
        let agents = agents(&cx(dir.path(), None, context));
        assert!(agents["g-scout"].get("omitClaudeMd").is_none());
        assert_eq!(agents["g-scribe"]["omitClaudeMd"], true);
    }

    #[test]
    fn a_confined_run_is_wrapped_with_the_harness_sandbox_off() {
        let dir = tempfile::tempdir().unwrap();
        let mut cx = cx(dir.path(), None, ContextSpec::default());
        cx.confinement = Some(Arc::new(Recording(
            vec![dir.path().join("ws/w")],
            dir.path().join("scratch"),
        )));
        let launch = launch(Path::new("/opt/claude"), &cx, || "id".into()).unwrap();
        assert_eq!(launch.spec.program, PathBuf::from("/usr/bin/confined"));
        assert_eq!(launch.spec.args[0], "/opt/claude");
        assert_eq!(
            launch.spec.env["TMPDIR"],
            dir.path().join("scratch").display().to_string()
        );
        let settings: Value = serde_json::from_slice(
            &std::fs::read(flag(&launch.spec.args, "--settings").unwrap()).unwrap(),
        )
        .unwrap();
        assert_eq!(settings["sandbox"]["enabled"], false);
    }

    #[test]
    fn instruction_files_above_the_workspace_and_in_the_config_root_are_left_out() {
        let dir = tempfile::tempdir().unwrap();
        let cx = cx(dir.path(), None, ContextSpec::default());
        let excludes = settings(&cx)["claudeMdExcludes"].clone();
        let excludes: Vec<String> = serde_json::from_value(excludes).unwrap();
        let path = |rel: &str| dir.path().join(rel).display().to_string();
        for excluded in [
            path("ws/CLAUDE.md"),
            path("ws/.claude/rules/**"),
            path("CLAUDE.local.md"),
            path("home/CLAUDE.md"),
            path("home/rules/**"),
            "/CLAUDE.md".to_string(),
        ] {
            assert!(excludes.contains(&excluded), "{excluded}: {excludes:?}");
        }
        assert!(
            excludes.iter().all(|p| !p.starts_with(&path("ws/w"))),
            "the checkout's own files stay: {excludes:?}"
        );
    }

    #[test]
    fn in_the_default_root_the_session_is_under_the_working_directory_s_name() {
        let dir = tempfile::tempdir().unwrap();
        let mut cx = cx(dir.path(), None, ContextSpec::default()).session;
        assert_eq!(
            project_dir(&cx),
            dir.path().join("home/projects/issue-7"),
            "a root of its own is named by the session key"
        );
        let default = PathBuf::from(std::env::var_os("HOME").expect("HOME")).join(".claude");
        cx.account_home.dir = default.clone();
        cx.workspace_root = PathBuf::from("/Users/me/.gremlet/worker/ws/iss_01a2");
        assert_eq!(
            project_dir(&cx),
            default.join("projects/-Users-me--gremlet-worker-ws-iss-01a2")
        );
    }

    #[test]
    fn in_the_default_root_a_workspace_root_behind_a_link_is_named_by_its_target() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real");
        std::fs::create_dir_all(real.join("ws")).unwrap();
        let linked = dir.path().join("linked");
        std::os::unix::fs::symlink(&real, &linked).unwrap();
        let mut cx = cx(dir.path(), None, ContextSpec::default()).session;
        let default = PathBuf::from(std::env::var_os("HOME").expect("HOME")).join(".claude");
        cx.account_home.dir = default.clone();
        cx.workspace_root = linked.join("ws");
        let name = |path: &Path| {
            path.display()
                .to_string()
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
                .collect::<String>()
        };
        let target = std::fs::canonicalize(real.join("ws")).unwrap();
        assert_eq!(
            project_dir(&cx),
            default.join("projects").join(name(&target))
        );
        assert_ne!(name(&target), name(&linked.join("ws")));
    }

    #[test]
    fn the_default_root_is_passed_by_leaving_the_config_dir_unset() {
        let subscription = Credential::Subscription {
            provider: "anthropic".into(),
        };
        let default = PathBuf::from(std::env::var_os("HOME").expect("HOME")).join(".claude");
        let env = home_env(&default, &subscription);
        assert!(!env.contains_key(CONFIG_DIR_ENV), "{env:?}");
        assert_eq!(env["DISABLE_AUTOUPDATER"], "1");
        assert_eq!(env["CLAUDE_CODE_DISABLE_AUTO_MEMORY"], "1");
        let other = default.with_file_name(".claude-other");
        assert_eq!(
            home_env(&other, &subscription)[CONFIG_DIR_ENV],
            other.display().to_string()
        );
    }

    #[test]
    fn an_api_key_reaches_the_process_environment_only() {
        let dir = tempfile::tempdir().unwrap();
        let mut cx = cx(dir.path(), None, ContextSpec::default());
        cx.session.account_home.credential = Credential::ApiKey {
            provider: "anthropic".into(),
            key: gremlet_harness::Secret::new("sk-test-123"),
        };
        let launch = launch(Path::new("/opt/claude"), &cx, || "id".into()).unwrap();
        assert_eq!(launch.spec.env["ANTHROPIC_API_KEY"], "sk-test-123");
        assert!(launch.spec.args.iter().all(|a| !a.contains("sk-test-123")));
        for entry in std::fs::read_dir(&cx.run_dir).unwrap().flatten() {
            let text = std::fs::read_to_string(entry.path()).unwrap();
            assert!(!text.contains("sk-test-123"), "{}", entry.path().display());
        }
    }
}
