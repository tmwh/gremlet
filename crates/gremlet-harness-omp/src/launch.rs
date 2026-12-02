//! The launch of one run attempt: the files the adapter writes into the run directory and the
//! command line (architecture sections 3.2, 3.5, 3.7, 3.8). The roster is an extension directory
//! of agent files, the Gremlet toolset a private plugin directory, the lead's instructions an
//! appended system prompt file, and the settings a configuration overlay. The session lives in
//! a directory under the meta directory, given with `--session-dir`. The permission gate is an
//! extension file of its own, rewritten at every launch.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use gremlet_harness::{
    AccountHome, Credential, Error, NativeFiles, ProcessSpec, Result, RosterAgent, RunCx,
    SessionCx, described_with_disciplines, instructed_with_disciplines,
};
use serde_json::{Map, Value, json};

/// oh-my-pi's agent directory: the account home.
pub(crate) const HOME_ENV: &str = "PI_CODING_AGENT_DIR";

/// The files of a login in an agent directory: the database that holds the credentials. SQLite
/// follows the link, so its journal and lock files stay beside the standard one.
pub(crate) const LOGIN_FILES: [&str; 1] = ["agent.db"];

/// The gate extension, with `__GREMLET_GATE__` standing for its announcement.
const GATE: &str = include_str!("gate.ts");

/// The standard agent directory of the worker's user, where its login is (D70).
pub(crate) fn standard_home() -> Option<PathBuf> {
    gremlet_harness::standard_root(HOME_ENV, ".omp/agent")
}

/// The agents oh-my-pi bundles. They are disabled in every run unless a roster agent has the same
/// name, so that the roster is the only set of subagents the lead can call.
const BUNDLED_AGENTS: [&str; 5] = ["task", "sonic", "scout", "reviewer", "security-reviewer"];

/// The providers an API key can be given for, and the variable oh-my-pi reads it from. A
/// provider of a subscription, such as openai-codex, has none: it takes only a login.
pub const KEY_VARIABLES: [(&str, &str); 3] = [
    ("anthropic", "ANTHROPIC_API_KEY"),
    ("google", "GEMINI_API_KEY"),
    ("openai", "OPENAI_API_KEY"),
];

/// The environment of every oh-my-pi process the adapter starts in an account home: the agent
/// directory, the version check off, and an API key in the provider's variable.
pub(crate) fn home_env(home: &AccountHome) -> BTreeMap<String, String> {
    let mut env = BTreeMap::from([
        (HOME_ENV.to_string(), home.dir.display().to_string()),
        ("PI_SKIP_VERSION_CHECK".to_string(), "1".to_string()),
    ]);
    if let Credential::ApiKey { provider, key } = &home.credential {
        let var = KEY_VARIABLES
            .iter()
            .find(|(name, _)| name == provider)
            .map_or("OPENAI_API_KEY", |(_, var)| var);
        env.insert(var.into(), key.expose().to_string());
    }
    env
}

/// The provider of the run's credential: the worker's login or the organization's key. The gate
/// lets oh-my-pi call only this provider's models (section 3.8).
pub(crate) fn credential_provider(cx: &RunCx) -> &str {
    let (Credential::Subscription { provider } | Credential::ApiKey { provider, .. }) =
        &cx.session.account_home.credential;
    provider
}

/// The session directory: Gremlet's, under the meta directory, so that no working directory
/// decides where the session is kept (section 6.1).
pub(crate) fn sessions_dir(cx: &SessionCx) -> PathBuf {
    cx.meta_dir.join("omp-sessions")
}

/// A YAML scalar: a JSON string is one.
fn yaml(s: &str) -> String {
    Value::String(s.to_string()).to_string()
}

/// A roster agent as an oh-my-pi agent file: front matter and the instructions as the body. The
/// tool allow-list limits built-in tools only; MCP tools stay available (G-3).
pub(crate) fn agent_file(agent: &RosterAgent, disciplines: &[String]) -> String {
    let mut s = format!(
        "---\nname: {}\ndescription: {}\n",
        yaml(&agent.handle),
        yaml(&described_with_disciplines(&agent.description, disciplines))
    );
    if let Some(model) = &agent.model {
        s.push_str(&format!("model: {}\n", yaml(model)));
    }
    if let Some(effort) = &agent.effort {
        s.push_str(&format!("thinking-level: {}\n", yaml(effort)));
    }
    if let Some(tools) = &agent.tools {
        s.push_str(&format!("tools: {}\n", json!(tools)));
    }
    s.push_str("---\n");
    s.push_str(&instructed_with_disciplines(
        &agent.instructions,
        disciplines,
    ));
    s.push('\n');
    s
}

/// The configuration overlay: MCP servers hosted in the session and not by the per-user daemon,
/// MCP tools as tools and not shell sub-commands, the bundled agents off, and the team's
/// compaction threshold as a fixed trigger (D69).
pub(crate) fn overlay(cx: &RunCx) -> String {
    let disabled: Vec<&str> = BUNDLED_AGENTS
        .into_iter()
        .filter(|name| cx.team.roster.iter().all(|a| a.handle != *name))
        .collect();
    let mut overlay = format!(
        "mcp:\n  shared: false\ntools:\n  commands: false\ntask:\n  disabledAgents: {}\n",
        json!(disabled)
    );
    if let Some(tokens) = cx.context.compaction.threshold_tokens {
        overlay.push_str(&format!("compaction:\n  thresholdTokens: {tokens}\n"));
    }
    overlay
}

/// The plugin manifest and server map that attach the MCP servers for this session. The server
/// map must be named `.mcp.json`: oh-my-pi ignores `mcp.json` in a plugin directory.
pub(crate) fn mcp_servers(cx: &RunCx) -> Value {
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

fn write(path: &Path, contents: &[u8]) -> Result<String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|source| Error::Io {
            context: format!("create {}", dir.display()),
            source,
        })?;
    }
    std::fs::write(path, contents).map_err(|source| Error::Io {
        context: format!("write {}", path.display()),
        source,
    })?;
    Ok(path.display().to_string())
}

/// Writes the run's files and returns the command that starts (or resumes) the session.
/// oh-my-pi's own approvals are off (`yolo`): the gate asks the worker about every tool call.
/// Skills, extensions, and agents other than the run's own are not loaded.
pub(crate) fn launch(program: &Path, cx: &RunCx) -> Result<ProcessSpec> {
    let dir = &cx.run_dir;
    let ext = dir.join("ext");
    for agent in &cx.team.roster {
        write(
            &ext.join("agents").join(format!("{}.md", agent.handle)),
            agent_file(agent, &cx.team.disciplines).as_bytes(),
        )?;
    }
    let gate = write(
        &dir.join("gate").join("gremlet-gate.ts"),
        GATE.replace(
            "__GREMLET_GATE__",
            &crate::stream::gate_status(credential_provider(cx)),
        )
        .as_bytes(),
    )?;
    let overlay = write(&dir.join("overlay.yml"), overlay(cx).as_bytes())?;
    let system = write(
        &dir.join("append-system-prompt.md"),
        cx.team.lead.instructions.as_bytes(),
    )?;
    let session = &cx.session;
    let sessions = sessions_dir(session);
    std::fs::create_dir_all(&sessions).map_err(|source| Error::Io {
        context: format!("create {}", sessions.display()),
        source,
    })?;
    let mut args: Vec<String> = vec![
        "--mode".into(),
        "rpc".into(),
        "--cwd".into(),
        session.workspace_root.display().to_string(),
        "--session-dir".into(),
        sessions.display().to_string(),
        "--model".into(),
        cx.team.lead.model.clone(),
    ];
    if let Some(effort) = &cx.team.lead.effort {
        args.extend(["--thinking".into(), effort.clone()]);
    }
    args.extend([
        "--config".into(),
        overlay,
        "--no-extensions".into(),
        "--no-skills".into(),
        "-e".into(),
        ext.display().to_string(),
        "-e".into(),
        gate,
        "--append-system-prompt".into(),
        system,
        "--approval-mode".into(),
        "yolo".into(),
    ]);
    if cx.context.native_files == NativeFiles::Hide {
        args.extend(["--no-context-files".into(), "--no-rules".into()]);
    }
    if !cx.mcp_servers.is_empty() {
        let plugin = dir.join("plugin");
        write(
            &plugin.join("plugin.json"),
            &serde_json::to_vec_pretty(&json!({
                "name": "gremlet",
                "version": "0.0.0",
                "description": "The Gremlet toolset for one session",
            }))?,
        )?;
        write(
            &plugin.join(".mcp.json"),
            &serde_json::to_vec_pretty(&mcp_servers(cx))?,
        )?;
        args.extend(["--plugin-dir".into(), plugin.display().to_string()]);
    }
    if let Some(id) = &session.harness_session_id {
        args.extend(["--resume".into(), id.clone()]);
    }
    Ok(ProcessSpec {
        program: program.to_path_buf(),
        args,
        env: home_env(&session.account_home),
        cwd: Some(session.workspace_root.clone()),
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::Arc;

    use gremlet_harness::confine::{Confinement, confine};
    use gremlet_harness::host::HostRuntime;
    use gremlet_harness::{
        CompactionSpec, ContextSpec, LeadAgent, McpServer, Secret, TeamSnapshot, WorkspaceHandle,
    };

    use super::*;

    struct Wrapper(Vec<PathBuf>, PathBuf);

    impl Confinement for Wrapper {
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

    pub(crate) fn cx(dir: &Path, resume: Option<&str>, context: ContextSpec) -> RunCx {
        RunCx {
            session: SessionCx {
                runtime: Arc::new(HostRuntime::new(dir, Default::default())),
                workspace: WorkspaceHandle { key: "w".into() },
                workspace_root: dir.join("ws/w"),
                account_home: AccountHome {
                    label: "sub".into(),
                    dir: dir.join("home"),
                    credential: Credential::Subscription {
                        provider: "openai-codex".into(),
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
                    model: "openai-codex/gpt-6-luna".into(),
                    effort: Some("low".into()),
                },
                roster: vec![
                    RosterAgent {
                        handle: "g-scout".into(),
                        description: "Scouts: \"fast\".".into(),
                        instructions: "You are g-scout.".into(),
                        model: Some("openai-codex/gpt-6-luna".into()),
                        effort: Some("low".into()),
                        tools: Some(vec!["read".into()]),
                    },
                    RosterAgent {
                        handle: "scout".into(),
                        description: "A roster agent named like a bundled one.".into(),
                        instructions: "You are scout.".into(),
                        ..Default::default()
                    },
                ],
                disciplines: Vec::new(),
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
    fn a_new_session_is_gated_and_keeps_long_text_off_the_command_line() {
        let dir = tempfile::tempdir().unwrap();
        let cx = cx(dir.path(), None, ContextSpec::default());
        let spec = launch(Path::new("/opt/omp"), &cx).unwrap();
        let args = &spec.args;
        assert_eq!(flag(args, "--mode"), Some("rpc"));
        assert_eq!(flag(args, "--approval-mode"), Some("yolo"));
        assert!(args.contains(&"--no-skills".to_string()));
        let extensions: Vec<&String> = args
            .iter()
            .zip(args.iter().skip(1))
            .filter(|(flag, _)| *flag == "-e")
            .map(|(_, value)| value)
            .collect();
        assert_eq!(extensions.len(), 2, "{args:?}");
        let gate = std::fs::read_to_string(extensions[1]).unwrap();
        assert!(
            gate.contains(r#"const GATE = {"gate":2,"provider":"openai-codex"};"#),
            "{gate}"
        );
        assert!(!gate.contains("__GREMLET_GATE__"));
        assert_eq!(flag(args, "--model"), Some("openai-codex/gpt-6-luna"));
        assert_eq!(flag(args, "--thinking"), Some("low"));
        assert_eq!(
            flag(args, "--session-dir"),
            Some(
                dir.path()
                    .join("meta/omp-sessions")
                    .display()
                    .to_string()
                    .as_str()
            )
        );
        assert!(args.contains(&"--no-extensions".to_string()));
        assert!(!args.contains(&"--no-context-files".to_string()));
        assert!(flag(args, "--resume").is_none());
        assert!(
            args.iter().all(|a| !a.contains(LONG)),
            "instructions on the command line"
        );
        let system =
            std::fs::read_to_string(flag(args, "--append-system-prompt").unwrap()).unwrap();
        assert!(system.starts_with(LONG));
        let ext = PathBuf::from(extensions[0]);
        let scout = std::fs::read_to_string(ext.join("agents/g-scout.md")).unwrap();
        assert_eq!(
            scout,
            "---\nname: \"g-scout\"\ndescription: \"Scouts: \\\"fast\\\".\"\nmodel: \"openai-codex/gpt-6-luna\"\nthinking-level: \"low\"\ntools: [\"read\"]\n---\nYou are g-scout.\n"
        );
        let overlay = std::fs::read_to_string(flag(args, "--config").unwrap()).unwrap();
        assert!(overlay.contains("shared: false"), "{overlay}");
        assert!(overlay.contains("commands: false"), "{overlay}");
        assert!(
            overlay.contains(r#"disabledAgents: ["task","sonic","reviewer","security-reviewer"]"#),
            "a bundled name the roster uses stays enabled: {overlay}"
        );
        let plugin = PathBuf::from(flag(args, "--plugin-dir").unwrap());
        let servers: Value =
            serde_json::from_slice(&std::fs::read(plugin.join(".mcp.json")).unwrap()).unwrap();
        assert_eq!(servers["mcpServers"]["gremlet"]["command"], "/opt/gremlet");
        assert!(plugin.join("plugin.json").exists());
        assert_eq!(
            spec.env[HOME_ENV],
            dir.path().join("home").display().to_string()
        );
        assert_eq!(spec.env["PI_SKIP_VERSION_CHECK"], "1");
        assert_eq!(spec.cwd.as_deref(), Some(dir.path().join("ws/w").as_path()));
    }

    #[test]
    fn a_resume_passes_the_id_and_hidden_native_files_are_off() {
        let dir = tempfile::tempdir().unwrap();
        let context = ContextSpec {
            native_files: NativeFiles::Hide,
            ..Default::default()
        };
        let spec = launch(
            Path::new("/opt/omp"),
            &cx(dir.path(), Some("01a2"), context),
        )
        .unwrap();
        assert_eq!(flag(&spec.args, "--resume"), Some("01a2"));
        assert!(spec.args.contains(&"--no-context-files".to_string()));
        assert!(spec.args.contains(&"--no-rules".to_string()));
    }

    /// The team's threshold goes to the per-run overlay, which spike S14 showed oh-my-pi honours.
    #[test]
    fn the_compaction_threshold_is_in_the_per_run_overlay() {
        let dir = tempfile::tempdir().unwrap();
        let plain = overlay(&cx(dir.path(), None, ContextSpec::default()));
        assert!(!plain.contains("compaction"), "{plain}");
        let context = ContextSpec {
            compaction: CompactionSpec {
                threshold_tokens: Some(120_000),
                restore: None,
            },
            ..Default::default()
        };
        let set = overlay(&cx(dir.path(), None, context));
        assert!(
            set.ends_with("compaction:\n  thresholdTokens: 120000\n"),
            "{set}"
        );
    }

    #[test]
    fn a_confined_run_wraps_the_whole_process_with_temporary_files_in_scratch() {
        let dir = tempfile::tempdir().unwrap();
        let cx = cx(dir.path(), None, ContextSpec::default());
        let wrapper = Wrapper(vec![dir.path().join("ws/w")], dir.path().join("scratch"));
        let spec = confine(launch(Path::new("/opt/omp"), &cx).unwrap(), Some(&wrapper)).unwrap();
        assert_eq!(spec.program, PathBuf::from("/usr/bin/confined"));
        assert_eq!(spec.args[0], "/opt/omp");
        assert_eq!(
            spec.env["TMPDIR"],
            dir.path().join("scratch").display().to_string()
        );
        assert_eq!(
            spec.env[HOME_ENV],
            dir.path().join("home").display().to_string()
        );
        assert!(!sessions_dir(&cx.session).starts_with(dir.path().join("ws/w")));
    }

    #[test]
    fn an_api_key_reaches_the_process_environment_only() {
        let dir = tempfile::tempdir().unwrap();
        let mut cx = cx(dir.path(), None, ContextSpec::default());
        cx.session.account_home.credential = Credential::ApiKey {
            provider: "openai".into(),
            key: Secret::new("sk-test-123"),
        };
        let spec = launch(Path::new("/opt/omp"), &cx).unwrap();
        assert_eq!(spec.env["OPENAI_API_KEY"], "sk-test-123");
        assert!(spec.args.iter().all(|a| !a.contains("sk-test-123")));
        let mut stack = vec![cx.run_dir.clone()];
        while let Some(path) = stack.pop() {
            if path.is_dir() {
                stack.extend(
                    std::fs::read_dir(&path)
                        .unwrap()
                        .flatten()
                        .map(|e| e.path()),
                );
            } else {
                let text = std::fs::read_to_string(&path).unwrap();
                assert!(!text.contains("sk-test-123"), "{}", path.display());
            }
        }
    }
}
