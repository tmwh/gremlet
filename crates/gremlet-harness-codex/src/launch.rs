//! What a run is started with: the app-server command line and environment, the role file of
//! each roster agent, and the `thread/start` parameters that carry the roster, the MCP servers,
//! the lead's instructions, and the permission settings (architecture sections 3.2 to 3.8).

use std::path::{Path, PathBuf};

use gremlet_harness::{
    AccountHome, Credential, Error, NativeFiles, ProcessSpec, Result, RosterAgent, RunCx,
    described_with_disciplines, instructed_with_disciplines,
};
use serde_json::{Map, Value, json};

/// The config root Codex CLI reads.
pub(crate) const HOME_ENV: &str = "CODEX_HOME";

/// The files of a login in a Codex home: the credential and the lock Codex holds while it
/// refreshes it.
const LOGIN_FILES: [&str; 2] = ["auth.json", "auth.lock"];

/// The standard Codex home of the worker's user, where its login is (D70).
pub(crate) fn standard_home() -> Option<PathBuf> {
    gremlet_harness::standard_root(HOME_ENV, ".codex")
}

/// Makes `dir` a Codex home of Gremlet's own whose login files are links to `standard`'s.
pub(crate) fn link_login(dir: &Path, standard: &Path) -> std::io::Result<()> {
    gremlet_harness::link_login(dir, standard, &LOGIN_FILES)
}

/// `codex app-server` for this account home. Settings are passed with `-c` so that nothing is
/// written into the home but what the harness writes itself; an API key's login stays in memory.
pub(crate) fn app_server(program: &Path, home: &AccountHome) -> ProcessSpec {
    let store = match home.credential {
        Credential::ApiKey { .. } => "ephemeral",
        Credential::Subscription { .. } => "file",
    };
    let mut args = vec!["app-server".to_string()];
    for setting in [
        "check_for_update_on_startup=false",
        "analytics.enabled=false",
        "notify=[]",
        &format!("cli_auth_credentials_store=\"{store}\""),
    ] {
        args.extend(["-c".to_string(), setting.to_string()]);
    }
    ProcessSpec {
        program: program.to_path_buf(),
        args,
        env: [(HOME_ENV.to_string(), home.dir.display().to_string())].into(),
        cwd: None,
    }
}

/// A TOML basic string.
fn toml_string(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\u{:04X}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A roster agent as a Codex role file. A tool allow-list can switch off only the shell and web
/// search for one role; everything else is session-wide (D39).
pub(crate) fn role_file(agent: &RosterAgent, disciplines: &[String]) -> String {
    let mut toml = format!(
        "name = {}\ndescription = {}\ndeveloper_instructions = {}\n",
        toml_string(&agent.handle),
        toml_string(&described_with_disciplines(&agent.description, disciplines)),
        toml_string(&instructed_with_disciplines(
            &agent.instructions,
            disciplines
        )),
    );
    if let Some(model) = &agent.model {
        toml.push_str(&format!("model = {}\n", toml_string(model)));
    }
    if let Some(effort) = &agent.effort {
        toml.push_str(&format!(
            "model_reasoning_effort = {}\n",
            toml_string(effort)
        ));
    }
    if let Some(tools) = &agent.tools {
        let allows = |name: &str| tools.iter().any(|t| t == name);
        if !allows("web_search") {
            toml.push_str("web_search = \"disabled\"\n");
        }
        if !allows("shell") {
            toml.push_str("\n[features]\nshell_tool = false\n");
        }
    }
    toml
}

/// Writes the role files into the run directory and returns the parameters shared by
/// `thread/start` and `thread/resume`. Without a confinement the harness's own sandbox
/// confines writes to the workspace; with one, the sandbox is off because the confinement wraps
/// the whole process (section 7.7). Every command and edit outside the trusted set asks.
pub(crate) fn thread_params(cx: &RunCx) -> Result<Value> {
    let dir = cx.run_dir.join("agents");
    std::fs::create_dir_all(&dir).map_err(|source| Error::Io {
        context: format!("create {}", dir.display()),
        source,
    })?;
    let mut agents = Map::new();
    for agent in &cx.team.roster {
        let path = dir.join(format!("{}.toml", agent.handle));
        std::fs::write(&path, role_file(agent, &cx.team.disciplines)).map_err(|source| {
            Error::Io {
                context: format!("write {}", path.display()),
                source,
            }
        })?;
        agents.insert(
            agent.handle.clone(),
            json!({"description": agent.description, "config_file": path}),
        );
    }
    let servers: Map<String, Value> = cx
        .mcp_servers
        .iter()
        .map(|s| {
            (
                s.key.clone(),
                json!({"command": s.command, "args": s.args, "required": true}),
            )
        })
        .collect();
    let mut config = json!({"agents": agents, "mcp_servers": servers});
    if cx.context.native_files == NativeFiles::Hide {
        config["project_doc_max_bytes"] = json!(0);
    }
    if let Some(tokens) = cx.context.compaction.threshold_tokens {
        config["model_auto_compact_token_limit"] = json!(tokens);
    }
    let sandbox = if cx.confinement.is_some() {
        "danger-full-access"
    } else {
        "workspace-write"
    };
    Ok(json!({
        "cwd": cx.session.workspace_root,
        "model": cx.team.lead.model,
        "approvalPolicy": "untrusted",
        "sandbox": sandbox,
        "developerInstructions": cx.team.lead.instructions,
        "config": config,
    }))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use gremlet_harness::host::HostRuntime;
    use gremlet_harness::{
        CompactionSpec, ContextSpec, LeadAgent, SessionCx, TeamSnapshot, WorkspaceHandle,
    };

    use super::*;

    /// The team's threshold is Codex's `model_auto_compact_token_limit`, set for this thread
    /// only in the `thread/start` config and not in any config file.
    #[test]
    fn the_compaction_threshold_is_in_the_threads_config() {
        let dir = tempfile::tempdir().unwrap();
        let cx = |threshold_tokens| RunCx {
            session: SessionCx {
                runtime: Arc::new(HostRuntime::new(dir.path(), Default::default())),
                workspace: WorkspaceHandle { key: "w".into() },
                workspace_root: dir.path().join("ws/w"),
                account_home: AccountHome {
                    label: "sub".into(),
                    dir: dir.path().join("home"),
                    credential: Credential::Subscription {
                        provider: "openai".into(),
                    },
                },
                meta_dir: dir.path().join("meta"),
                session_key: "issue-7".into(),
                harness_session_id: None,
            },
            run_dir: dir.path().join("meta/runs/1"),
            team: TeamSnapshot {
                lead: LeadAgent {
                    instructions: "Lead.".into(),
                    model: "gpt-6-luna".into(),
                    effort: None,
                },
                roster: Vec::new(),
                disciplines: Vec::new(),
            },
            mcp_servers: Vec::new(),
            context: ContextSpec {
                compaction: CompactionSpec {
                    threshold_tokens,
                    restore: None,
                },
                ..Default::default()
            },
            confinement: None,
        };
        let plain = thread_params(&cx(None)).unwrap();
        assert!(
            plain["config"]
                .get("model_auto_compact_token_limit")
                .is_none()
        );
        let set = thread_params(&cx(Some(120_000))).unwrap();
        assert_eq!(set["config"]["model_auto_compact_token_limit"], 120_000);
    }

    #[test]
    fn the_login_files_are_links_into_the_standard_home_and_nothing_is_written_there() {
        let scratch = tempfile::tempdir().unwrap();
        let standard = scratch.path().join("standard");
        std::fs::create_dir_all(&standard).unwrap();
        std::fs::write(standard.join("auth.json"), "{}").unwrap();
        let dir = scratch.path().join("homes/codex");

        link_login(&dir, &standard).unwrap();
        link_login(&dir, &standard).unwrap();
        for name in LOGIN_FILES {
            assert_eq!(
                std::fs::read_link(dir.join(name)).unwrap(),
                standard.join(name)
            );
        }
        let mut written: Vec<_> = std::fs::read_dir(&standard)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        written.sort();
        assert_eq!(written, ["auth.json"]);

        let moved = scratch.path().join("moved");
        link_login(&dir, &moved).unwrap();
        assert_eq!(
            std::fs::read_link(dir.join("auth.json")).unwrap(),
            moved.join("auth.json")
        );

        std::fs::remove_file(dir.join("auth.json")).unwrap();
        std::fs::write(dir.join("auth.json"), "{}").unwrap();
        assert!(link_login(&dir, &standard).is_err());
        assert_eq!(std::fs::read(dir.join("auth.json")).unwrap(), b"{}");
    }

    #[test]
    fn strings_are_valid_toml_whatever_they_hold() {
        assert_eq!(
            toml_string("a \"b\" \\ c\nd\u{7}"),
            r#""a \"b\" \\ c\nd\u0007""#
        );
    }

    #[test]
    fn a_role_file_carries_the_roster_entry_and_the_limits_codex_can_enforce() {
        let agent = RosterAgent {
            handle: "g-scout".into(),
            description: "Scouts.".into(),
            instructions: "Say SCOUT.".into(),
            model: Some("gpt-6-luna".into()),
            effort: Some("low".into()),
            tools: Some(vec!["shell".into()]),
        };
        assert_eq!(
            role_file(&agent, &[]),
            "name = \"g-scout\"\ndescription = \"Scouts.\"\ndeveloper_instructions = \"Say SCOUT.\"\nmodel = \"gpt-6-luna\"\nmodel_reasoning_effort = \"low\"\nweb_search = \"disabled\"\n"
        );
        let no_tools = RosterAgent {
            tools: Some(Vec::new()),
            ..agent.clone()
        };
        assert!(role_file(&no_tools, &[]).ends_with("\n[features]\nshell_tool = false\n"));
        let disciplines = vec!["engineering".to_owned(), "platform".to_owned()];
        let filed = role_file(&agent, &disciplines);
        assert!(
            filed.contains("description = \"Scouts. Disciplines: engineering, platform.\""),
            "{filed}"
        );
        assert!(
            filed.contains("developer_instructions = \"Disciplines: engineering, platform."),
            "{filed}"
        );
    }

    #[test]
    fn the_app_server_keeps_an_api_key_login_in_memory() {
        let home = AccountHome {
            label: "k".into(),
            dir: "/homes/k".into(),
            credential: Credential::ApiKey {
                provider: "openai".into(),
                key: gremlet_harness::Secret::new("sk-test"),
            },
        };
        let spec = app_server(Path::new("/opt/codex"), &home);
        assert_eq!(spec.args[0], "app-server");
        assert!(
            spec.args
                .contains(&"cli_auth_credentials_store=\"ephemeral\"".to_string())
        );
        assert_eq!(spec.env[HOME_ENV], "/homes/k");
        assert!(!format!("{spec:?}").contains("sk-test"));
    }
}
