//! The worker's permission rules (architecture section 3.8). A harness prompt whose target is
//! inside the issue's workspace is allowed, one whose target is outside it is denied, and every
//! other prompt goes to the platform.

use std::path::{Component, Path, PathBuf};

use gremlet_harness::{IsolationLevel, McpServer, PermissionDecision, WorkspacePaths};
use serde_json::Value;

/// What the agent reads when a rule denies a prompt.
pub(crate) const OUTSIDE_WORKSPACE: &str =
    "The worker's rules deny this: it touches a path outside the issue's workspace.";

/// Refuses MCP server keys the `toolset_server` rule could take for the toolset's: a second
/// server keyed like the toolset, and any key with `__`, which Claude Code puts between a server
/// key and a tool name (`mcp__<key>__<tool>`), so that a server keyed `gremlet__x` would name
/// its tools `mcp__gremlet__x__<tool>`.
pub(crate) fn check_server_keys(servers: &[McpServer], toolset: &str) -> Result<(), String> {
    if let Some(server) = servers
        .iter()
        .find(|s| s.key.is_empty() || s.key.contains("__"))
    {
        return Err(format!(
            "the MCP server key {:?} is empty or contains \"__\"",
            server.key
        ));
    }
    if servers.iter().filter(|s| s.key == toolset).count() != 1 {
        return Err(format!(
            "the MCP server key {toolset:?} is reserved for the worker's toolset"
        ));
    }
    Ok(())
}

/// A decision taken by a rule, and the rule's name.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Ruling {
    pub(crate) rule: &'static str,
    pub(crate) decision: PermissionDecision,
}

/// The rules for one attempt: its harness and its workspace.
pub(crate) struct Rules {
    harness: String,
    /// The workspace root as the harness sees it.
    inside: PathBuf,
    /// The same directory on the worker's filesystem.
    outside: PathBuf,
    /// `outside` with symbolic links resolved; `None` when it cannot be resolved, and then no
    /// rule applies.
    root: Option<PathBuf>,
    isolation: IsolationLevel,
    /// The key of the MCP server the worker itself creates for the run's injected toolset. Any
    /// other server, configured by a team, a project, or the harness, is not it.
    toolset: String,
}

impl Rules {
    pub(crate) fn new(
        harness: &str,
        paths: &WorkspacePaths,
        isolation: IsolationLevel,
        toolset: &str,
    ) -> Self {
        Self {
            harness: harness.to_owned(),
            inside: paths.inside.clone(),
            outside: paths.outside.clone(),
            root: paths.outside.canonicalize().ok(),
            isolation,
            toolset: toolset.to_owned(),
        }
    }

    fn is_toolset(&self, server: &str) -> bool {
        server == self.toolset
    }

    /// The ruling on a prompt, or `None` when no rule covers it.
    pub(crate) fn decide(&self, tool: &str, input: &Value) -> Option<Ruling> {
        self.root.as_ref()?;
        let toolset = Some(Ruling {
            rule: "toolset_server",
            decision: PermissionDecision::Allow,
        });
        match (self.harness.as_str(), tool) {
            ("codex", tool)
                if tool
                    .strip_prefix("mcp:")
                    .is_some_and(|s| self.is_toolset(s))
                    && input["_meta"]["codex_approval_kind"] == "mcp_tool_call" =>
            {
                toolset
            }
            ("claude-code", tool)
                if tool
                    .strip_prefix("mcp__")
                    .and_then(|rest| rest.split_once("__"))
                    .is_some_and(|(server, _)| self.is_toolset(server)) =>
            {
                toolset
            }
            ("codex", "shell") => {
                if !input["networkApprovalContext"].is_null()
                    || !matches!(
                        input["kind"].as_str(),
                        None | Some("command" | "writeStdin")
                    )
                {
                    return None;
                }
                self.within("command_in_workspace", [input["cwd"].as_str()?])
            }
            ("codex", "apply_patch") => {
                if !input["grantRoot"].is_null() {
                    return None;
                }
                let paths: Vec<&str> = input["paths"]
                    .as_array()?
                    .iter()
                    .filter_map(Value::as_str)
                    .collect();
                if paths.is_empty() {
                    return None;
                }
                self.within("write_in_workspace", paths)
            }
            ("claude-code", "Edit" | "MultiEdit" | "Write") => {
                self.within("write_in_workspace", [input["file_path"].as_str()?])
            }
            ("claude-code", "NotebookEdit") => {
                self.within("write_in_workspace", [input["notebook_path"].as_str()?])
            }
            ("claude-code", "Read") => {
                self.within("read_in_workspace", [input["file_path"].as_str()?])
            }
            ("claude-code", "Glob" | "Grep") => {
                self.within("read_in_workspace", [input["path"].as_str().unwrap_or(".")])
            }
            ("claude-code", "Bash") => Some(Ruling {
                rule: match self.isolation {
                    IsolationLevel::HostDir => "shell_on_personal_worker",
                    IsolationLevel::Container | IsolationLevel::MicroVm => "shell_in_container",
                },
                decision: PermissionDecision::Allow,
            }),
            _ => None,
        }
    }

    fn within<'a>(
        &self,
        rule: &'static str,
        paths: impl IntoIterator<Item = &'a str>,
    ) -> Option<Ruling> {
        let ruling = if paths.into_iter().all(|path| self.contains(path)) {
            Ruling {
                rule,
                decision: PermissionDecision::Allow,
            }
        } else {
            Ruling {
                rule: "outside_workspace",
                decision: PermissionDecision::Deny {
                    message: OUTSIDE_WORKSPACE.to_owned(),
                },
            }
        };
        Some(ruling)
    }

    /// Whether `path`, as the harness names it, is inside the workspace once `..` and symbolic
    /// links are followed the way the operating system follows them.
    fn contains(&self, path: &str) -> bool {
        let Some(root) = &self.root else {
            return false;
        };
        let path = Path::new(path);
        let absolute = if path.is_absolute() {
            path.to_path_buf()
        } else {
            self.inside.join(path)
        };
        let on_worker = match absolute.strip_prefix(&self.inside) {
            Ok(rest) => self.outside.join(rest),
            Err(_) if self.isolation == IsolationLevel::HostDir => absolute,
            Err(_) => return false,
        };
        resolve(&on_worker).is_some_and(|resolved| resolved.starts_with(root))
    }
}

/// `path` resolved one component at a time: a symbolic link is followed where it occurs, so a
/// later `..` leaves the link's target, as it does for the operating system. Components that do
/// not exist yet are kept as they are. `None` when a link cannot be followed.
fn resolve(path: &Path) -> Option<PathBuf> {
    let mut resolved = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Prefix(_) | Component::RootDir => resolved.push(component.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                resolved.pop();
            }
            Component::Normal(name) => {
                resolved.push(name);
                if std::fs::symlink_metadata(&resolved).is_ok() {
                    resolved = resolved.canonicalize().ok()?;
                }
            }
        }
    }
    Some(resolved)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    struct Fixture {
        _dir: tempfile::TempDir,
        root: PathBuf,
        elsewhere: PathBuf,
    }

    fn fixture() -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().canonicalize().unwrap();
        let root = base.join("ws");
        let elsewhere = base.join("elsewhere");
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::create_dir_all(&elsewhere).unwrap();
        std::os::unix::fs::symlink(&elsewhere, root.join("out")).unwrap();
        std::os::unix::fs::symlink(root.join("src"), root.join("in")).unwrap();
        std::os::unix::fs::symlink(elsewhere.join("missing"), root.join("dangling")).unwrap();
        Fixture {
            _dir: dir,
            root,
            elsewhere,
        }
    }

    fn host(harness: &str, f: &Fixture) -> Rules {
        Rules::new(
            harness,
            &WorkspacePaths {
                inside: f.root.clone(),
                outside: f.root.clone(),
            },
            IsolationLevel::HostDir,
            "gremlet",
        )
    }

    fn container(f: &Fixture) -> Rules {
        Rules::new(
            "claude-code",
            &WorkspacePaths {
                inside: PathBuf::from("/workspace"),
                outside: f.root.clone(),
            },
            IsolationLevel::Container,
            "gremlet",
        )
    }

    fn rule(ruling: Option<Ruling>) -> Option<&'static str> {
        ruling.map(|r| r.rule)
    }

    fn path(f: &Fixture, rest: &str) -> String {
        f.root.join(rest).display().to_string()
    }

    #[test]
    fn claude_code_writes_inside_the_workspace_are_allowed() {
        let f = fixture();
        let rules = host("claude-code", &f);
        for (tool, key) in [
            ("Edit", "file_path"),
            ("MultiEdit", "file_path"),
            ("Write", "file_path"),
            ("NotebookEdit", "notebook_path"),
        ] {
            let ruling = rules.decide(tool, &json!({ key: path(&f, "src/new.txt") }));
            let allowed = Ruling {
                rule: "write_in_workspace",
                decision: PermissionDecision::Allow,
            };
            assert_eq!(ruling, Some(allowed), "{tool}");
        }
        assert_eq!(
            rule(rules.decide("Write", &json!({"file_path": "src/relative.txt"}))),
            Some("write_in_workspace")
        );
        assert_eq!(
            rule(rules.decide("Write", &json!({"file_path": path(&f, "in/linked.txt")}))),
            Some("write_in_workspace")
        );
        assert_eq!(
            rule(rules.decide("Write", &json!({"file_path": path(&f, "src/../x.txt")}))),
            Some("write_in_workspace")
        );
    }

    #[test]
    fn a_path_that_escapes_the_root_through_dots_or_a_link_is_denied() {
        let f = fixture();
        let rules = host("claude-code", &f);
        let escapes = [
            f.elsewhere.join("x.txt").display().to_string(),
            path(&f, "../elsewhere/x.txt"),
            path(&f, "src/../../elsewhere/x.txt"),
            "../elsewhere/x.txt".to_owned(),
            path(&f, "out/x.txt"),
            path(&f, "out/../x.txt"),
            path(&f, "dangling"),
            "/etc/hosts".to_owned(),
        ];
        for escape in escapes {
            let ruling = rules
                .decide("Write", &json!({ "file_path": escape }))
                .unwrap();
            assert_eq!(ruling.rule, "outside_workspace", "{escape}");
            assert!(
                matches!(&ruling.decision, PermissionDecision::Deny { message } if message == OUTSIDE_WORKSPACE),
                "{escape}"
            );
        }
    }

    #[test]
    fn claude_code_reads_follow_the_same_boundary() {
        let f = fixture();
        let rules = host("claude-code", &f);
        assert_eq!(
            rule(rules.decide("Read", &json!({"file_path": path(&f, "src/a.rs")}))),
            Some("read_in_workspace")
        );
        assert_eq!(
            rule(rules.decide("Grep", &json!({"pattern": "x"}))),
            Some("read_in_workspace")
        );
        let elsewhere = f.elsewhere.display().to_string();
        assert_eq!(
            rule(rules.decide("Glob", &json!({"pattern": "*", "path": elsewhere}))),
            Some("outside_workspace")
        );
    }

    #[test]
    fn claude_code_shell_is_allowed_on_a_personal_worker_and_in_a_container() {
        let f = fixture();
        assert_eq!(
            rule(host("claude-code", &f).decide("Bash", &json!({"command": "git commit -m x"}))),
            Some("shell_on_personal_worker")
        );
        assert_eq!(
            rule(container(&f).decide("Bash", &json!({"command": "rm -rf build"}))),
            Some("shell_in_container")
        );
    }

    #[test]
    fn a_container_path_is_judged_on_the_worker_side_of_the_mount() {
        let f = fixture();
        let rules = container(&f);
        assert_eq!(
            rule(rules.decide("Edit", &json!({"file_path": "/workspace/src/a.rs"}))),
            Some("write_in_workspace")
        );
        for escape in [
            "/workspace/out/a.rs",
            "/workspace/../etc/passwd",
            "/etc/passwd",
        ] {
            assert_eq!(
                rule(rules.decide("Edit", &json!({ "file_path": escape }))),
                Some("outside_workspace"),
                "{escape}"
            );
        }
    }

    #[test]
    fn codex_commands_are_judged_by_their_working_directory() {
        let f = fixture();
        let rules = host("codex", &f);
        let inside =
            json!({"command": "git commit -m x", "cwd": path(&f, "src"), "kind": "command"});
        assert_eq!(
            rule(rules.decide("shell", &inside)),
            Some("command_in_workspace")
        );
        let elsewhere = json!({"command": "ls", "cwd": f.elsewhere.display().to_string()});
        assert_eq!(
            rule(rules.decide("shell", &elsewhere)),
            Some("outside_workspace")
        );
        let linked = json!({"command": "ls", "cwd": path(&f, "out")});
        assert_eq!(
            rule(rules.decide("shell", &linked)),
            Some("outside_workspace")
        );
        let network = json!({
            "command": "curl x",
            "cwd": path(&f, ""),
            "networkApprovalContext": {"host": "x", "protocol": "https"},
        });
        assert_eq!(rules.decide("shell", &network), None);
        let human = json!({"command": "deploy", "cwd": path(&f, ""), "kind": "humanCommand"});
        assert_eq!(rules.decide("shell", &human), None);
        assert_eq!(rules.decide("shell", &json!({"command": "ls"})), None);
    }

    #[test]
    fn codex_patches_are_judged_by_every_path_they_touch() {
        let f = fixture();
        let rules = host("codex", &f);
        let inside = json!({"paths": [path(&f, "a.txt"), "src/b.txt"]});
        assert_eq!(
            rule(rules.decide("apply_patch", &inside)),
            Some("write_in_workspace")
        );
        let one_outside = json!({"paths": [path(&f, "a.txt"), path(&f, "../x")]});
        assert_eq!(
            rule(rules.decide("apply_patch", &one_outside)),
            Some("outside_workspace")
        );
        let grant = json!({"paths": [path(&f, "a.txt")], "grantRoot": "/"});
        assert_eq!(rules.decide("apply_patch", &grant), None);
        assert_eq!(rules.decide("apply_patch", &json!({"paths": []})), None);
    }

    #[test]
    fn only_the_toolset_server_the_worker_creates_is_allowed() {
        let f = fixture();
        let codex = host("codex", &f);
        let call = |server: &str, kind: &str| json!({"serverName": server, "_meta": {"codex_approval_kind": kind}});
        assert_eq!(
            rule(codex.decide("mcp:gremlet", &call("gremlet", "mcp_tool_call"))),
            Some("toolset_server")
        );
        assert_eq!(
            codex.decide("mcp:connector", &call("connector", "mcp_tool_call")),
            None
        );
        assert_eq!(codex.decide("mcp:gremlet", &call("gremlet", "form")), None);
        assert_eq!(codex.decide("mcp:gremlet", &json!({})), None);
        let claude = host("claude-code", &f);
        assert_eq!(
            rule(claude.decide("mcp__gremlet__comment_add", &json!({}))),
            Some("toolset_server")
        );
        for other in [
            "mcp__gremlet2__comment_add",
            "mcp__connector__send",
            "mcp__gremlet",
            "gremlet",
        ] {
            assert_eq!(claude.decide(other, &json!({})), None, "{other}");
        }

        let server = |key: &str| McpServer {
            key: key.into(),
            command: PathBuf::from("/bin/true"),
            args: Vec::new(),
        };
        let keys = |keys: &[&str]| {
            check_server_keys(
                &keys.iter().map(|k| server(k)).collect::<Vec<_>>(),
                "gremlet",
            )
        };
        assert_eq!(keys(&["gremlet"]), Ok(()));
        assert_eq!(keys(&["gremlet", "connector"]), Ok(()));
        assert_eq!(
            rule(claude.decide("mcp__gremlet__x__send", &json!({}))),
            Some("toolset_server"),
            "a server keyed gremlet__x would pass for the toolset, so its key is refused"
        );
        for refused in [
            &["gremlet", "gremlet__x"][..],
            &["gremlet", "a__b"],
            &["gremlet", "gremlet"],
            &["gremlet", ""],
            &["connector"],
            &["gremlet__x"],
        ] {
            assert!(keys(refused).is_err(), "{refused:?}");
        }
    }

    #[test]
    fn prompts_no_rule_covers_go_to_the_platform() {
        let f = fixture();
        assert_eq!(
            host("claude-code", &f).decide("WebFetch", &json!({"url": "x"})),
            None
        );
        assert_eq!(host("claude-code", &f).decide("Write", &json!({})), None);
        assert_eq!(host("codex", &f).decide("permissions", &json!({})), None);
        assert_eq!(host("codex", &f).decide("mcp:gremlet", &json!({})), None);
        assert_eq!(
            host("omp", &f).decide("bash", &json!({"details": "ls"})),
            None
        );
        let gone = f.root.join("nowhere");
        let missing = Rules::new(
            "claude-code",
            &WorkspacePaths {
                inside: gone.clone(),
                outside: gone,
            },
            IsolationLevel::HostDir,
            "gremlet",
        );
        assert_eq!(missing.decide("Bash", &json!({"command": "ls"})), None);
    }

    /// The rules with the inputs the container runtime gives them: its isolation level and its
    /// two views of the workspace. The shell is allowed because the container is the boundary,
    /// a path outside the mount is denied, and the checkouts line names directories relative to
    /// `/workspace`, never the worker's side of the mount.
    #[test]
    fn a_container_workspace_allows_its_shell_and_denies_paths_outside_the_mount() {
        use gremlet_harness::{WorkspaceHandle, WorkspaceRuntime as _};
        use gremlet_proto::v1;

        let f = fixture();
        let runtime = crate::container::ContainerRuntime::new(
            f.root.with_file_name("worker"),
            "/bin/true",
            crate::container::ContainerConfig::default(),
        );
        let paths = runtime.paths(&WorkspaceHandle { key: "ws-1".into() });
        assert_eq!(paths.inside, Path::new("/workspace"));
        std::fs::create_dir_all(paths.outside.join("app/.git")).unwrap();
        std::os::unix::fs::symlink(&f.elsewhere, paths.outside.join("out")).unwrap();
        let isolation = runtime.isolation();
        let claude = Rules::new("claude-code", &paths, isolation, "gremlet");
        assert_eq!(
            claude.decide("Bash", &json!({"command": "cargo test"})),
            Some(Ruling {
                rule: "shell_in_container",
                decision: PermissionDecision::Allow,
            })
        );
        for inside in ["/workspace/app/src/main.rs", "app/lib.rs"] {
            assert_eq!(
                rule(claude.decide("Write", &json!({ "file_path": inside }))),
                Some("write_in_workspace"),
                "{inside}"
            );
        }
        let worker_side = paths.outside.join("app/src/main.rs").display().to_string();
        let elsewhere = f.elsewhere.join("notes").display().to_string();
        for outside in [
            "/etc/passwd",
            "/workspace/../etc/passwd",
            "/workspace/out/notes",
            worker_side.as_str(),
            elsewhere.as_str(),
        ] {
            assert_eq!(
                rule(claude.decide("Write", &json!({ "file_path": outside }))),
                Some("outside_workspace"),
                "{outside}"
            );
        }
        let codex = Rules::new("codex", &paths, isolation, "gremlet");
        assert_eq!(
            rule(codex.decide("shell", &json!({"cwd": "/workspace/app"}))),
            Some("command_in_workspace")
        );
        assert_eq!(
            rule(codex.decide("shell", &json!({"cwd": "/tmp"}))),
            Some("outside_workspace")
        );

        let spec = v1::WorkspaceSpec {
            workspace_id: "ws-1".into(),
            repositories: vec![v1::RepositorySpec {
                url: "git@example.test:acme/app.git".into(),
                path: "app".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let text = super::super::workspace::checkouts_text(&spec, &paths.outside, "write").unwrap();
        assert!(
            text.contains("- `app/`: the repository app, on the branch `gremlet/ws-1`"),
            "{text}"
        );
        assert!(
            !text.contains(&paths.outside.display().to_string()),
            "{text}"
        );
    }
}
