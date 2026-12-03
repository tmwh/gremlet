//! The worker's permission rules (architecture section 3.8). A harness prompt whose target is
//! inside the issue's workspace is allowed, one whose target is outside it is denied, and every
//! other prompt goes to the platform.

use std::path::{Component, Path, PathBuf};

use gremlet_harness::{IsolationLevel, McpServer, PermissionDecision, WorkspacePaths};
use serde_json::{Map, Value, json};

/// What the agent reads when a rule denies a prompt.
pub(crate) const OUTSIDE_WORKSPACE: &str =
    "The worker's rules deny this: it touches a path outside the issue's workspace.";

/// Refuses MCP server keys the `toolset_server` rule could take for the toolset's: a second
/// server keyed like the toolset; any key with `__`, which Claude Code puts between a server
/// key and a tool name (`mcp__<key>__<tool>`), so that a server keyed `gremlet__x` would name
/// its tools `mcp__gremlet__x__<tool>`; and any key that starts with the toolset's key and a
/// character other than a letter or digit, because oh-my-pi joins them with one `_`
/// (`mcp__<key>_<tool>`) and a server keyed `gremlet_x` would name its tools
/// `mcp__gremlet_x_<tool>`.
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
    if let Some(server) = servers.iter().find(|s| {
        s.key.len() > toolset.len()
            && s.key.is_char_boundary(toolset.len())
            && s.key[..toolset.len()].eq_ignore_ascii_case(toolset)
            && !s.key[toolset.len()..].starts_with(|c: char| c.is_ascii_alphanumeric())
    }) {
        return Err(format!(
            "the MCP server key {:?} starts with the toolset's key {toolset:?}",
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

/// The longest command line a decision records, in characters.
pub(crate) const COMMAND_LIMIT: usize = 1000;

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
    /// Where the harness starts, as it sees it: what a relative path is taken from.
    start: PathBuf,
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
            start: paths.inside.clone(),
            outside: paths.outside.clone(),
            root: paths.outside.canonicalize().ok(),
            isolation,
            toolset: toolset.to_owned(),
        }
    }

    /// The harness starts in `dir`, a directory inside the workspace, rather than in its root.
    pub(crate) fn starting_in(mut self, dir: PathBuf) -> Self {
        self.start = dir;
        self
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
            ("omp", tool)
                if tool
                    .strip_prefix("mcp__")
                    .and_then(|rest| rest.strip_prefix(self.toolset.as_str()))
                    .is_some_and(|rest| rest.len() > 1 && rest.starts_with('_')) =>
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
            ("claude-code", "Bash") | ("omp", "bash" | "eval") => Some(Ruling {
                rule: match self.isolation {
                    IsolationLevel::HostDir => "shell_on_personal_worker",
                    IsolationLevel::Container | IsolationLevel::MicroVm => "shell_in_container",
                },
                decision: PermissionDecision::Allow,
            }),
            ("omp", "read") => {
                let path = input["path"].as_str()?;
                if path.starts_with("help://") && !path.contains(';') {
                    return Some(Ruling {
                        rule: "harness_docs",
                        decision: PermissionDecision::Allow,
                    });
                }
                self.within("read_in_workspace", &omp_paths(path)?)
            }
            ("omp", "glob" | "grep") => self.within(
                "read_in_workspace",
                &omp_paths(input["path"].as_str().unwrap_or("."))?,
            ),
            ("omp", "write") => {
                self.within("write_in_workspace", &omp_paths(input["path"].as_str()?)?)
            }
            ("omp", "edit") => self.within(
                "write_in_workspace",
                &omp_paths(&edit_targets(input["input"].as_str()?)?.join(";"))?,
            ),
            ("omp", "task" | "todo" | "wait") => Some(Ruling {
                rule: "coordination_tool",
                decision: PermissionDecision::Allow,
            }),
            _ => None,
        }
    }

    /// What the rules judge in a prompt, for the decision record: the paths of a read or a
    /// write, the command line and working directory of a shell call, the server and tool of an
    /// MCP call. Never the rest of the input, such as a write's content. `None` for a prompt
    /// whose subject the rules do not read.
    pub(crate) fn target(&self, tool: &str, input: &Value) -> Option<Value> {
        let paths = |paths: Vec<&str>| Some(json!({ "paths": paths }));
        let command = |command: &str, cwd: Option<&str>| {
            let mut target = Map::new();
            let cut: String = command.chars().take(COMMAND_LIMIT).collect();
            if cut.len() < command.len() {
                target.insert("truncated".into(), json!(true));
            }
            target.insert("command".into(), json!(cut));
            if let Some(cwd) = cwd {
                target.insert("cwd".into(), json!(cwd));
            }
            Some(Value::Object(target))
        };
        let mcp = |server: &str, tool: Option<&str>| match tool {
            Some(tool) => Some(json!({ "server": server, "tool": tool })),
            None => Some(json!({ "server": server })),
        };
        match (self.harness.as_str(), tool) {
            ("claude-code", "Edit" | "MultiEdit" | "Write" | "Read") => {
                paths(vec![input["file_path"].as_str()?])
            }
            ("claude-code", "NotebookEdit") => paths(vec![input["notebook_path"].as_str()?]),
            ("claude-code", "Glob" | "Grep") => paths(vec![input["path"].as_str().unwrap_or(".")]),
            ("claude-code", "Bash") => command(input["command"].as_str()?, None),
            ("claude-code", tool) => {
                let (server, tool) = tool.strip_prefix("mcp__")?.split_once("__")?;
                mcp(server, Some(tool))
            }
            ("codex", "shell") => {
                let line = match &input["command"] {
                    Value::String(line) => line.clone(),
                    Value::Array(words) => words
                        .iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join(" "),
                    _ => return None,
                };
                command(&line, input["cwd"].as_str())
            }
            ("codex", "apply_patch") => paths(
                input["paths"]
                    .as_array()?
                    .iter()
                    .filter_map(Value::as_str)
                    .collect(),
            ),
            ("codex", tool) => mcp(tool.strip_prefix("mcp:")?, None),
            ("omp", "read" | "write") => paths(vec![input["path"].as_str()?]),
            ("omp", "glob" | "grep") => paths(
                input["path"]
                    .as_str()
                    .unwrap_or(".")
                    .split(';')
                    .map(str::trim)
                    .collect(),
            ),
            ("omp", "edit") => {
                let targets = edit_targets(input["input"].as_str()?)?;
                paths(targets.iter().map(String::as_str).collect())
            }
            ("omp", "bash") => command(input["command"].as_str()?, input["cwd"].as_str()),
            ("omp", "eval") => command(input["code"].as_str()?, None),
            ("omp", tool) => {
                let rest = tool.strip_prefix("mcp__")?;
                let tool = rest
                    .strip_prefix(self.toolset.as_str())
                    .and_then(|rest| rest.strip_prefix('_'))?;
                mcp(&self.toolset, Some(tool))
            }
            _ => None,
        }
    }

    fn within<'a>(
        &self,
        rule: &'static str,
        paths: impl IntoIterator<Item = &'a (impl AsRef<str> + ?Sized + 'a)>,
    ) -> Option<Ruling> {
        let ruling = if paths.into_iter().all(|path| self.contains(path.as_ref())) {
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
            self.start.join(path)
        };
        let on_worker = match absolute.strip_prefix(&self.inside) {
            Ok(rest) => self.outside.join(rest),
            Err(_) if self.isolation == IsolationLevel::HostDir => absolute,
            Err(_) => return false,
        };
        resolve(&on_worker).is_some_and(|resolved| resolved.starts_with(root))
    }
}

/// Every path an oh-my-pi path argument could name, or `None` when one of them is not a local
/// path the rules can judge (a URL, an internal URI, or a home-relative path), so that the
/// platform decides. The argument can be a `;`-separated list with line selectors after a `:`
/// and glob patterns, so each entry is taken whole, before its first `:`, and up to its first
/// component with a glob character; a `..` after that component is not judged here.
fn omp_paths(spec: &str) -> Option<Vec<String>> {
    let mut paths = vec![spec.to_owned()];
    for entry in spec.split(';') {
        let entry = entry.trim();
        let entry = entry.strip_prefix('!').unwrap_or(entry);
        if entry.starts_with('~') || entry.contains("://") {
            return None;
        }
        for path in [Some(entry), entry.split_once(':').map(|(path, _)| path)]
            .into_iter()
            .flatten()
        {
            let mut parts = path.split('/');
            let base: Vec<&str> = parts
                .by_ref()
                .take_while(|part| !part.contains(['*', '?', '[', '{']))
                .collect();
            if parts.any(|part| part.contains("..")) {
                return None;
            }
            let base = base.join("/");
            paths.push(match base.as_str() {
                "" if path.starts_with('/') => "/".to_owned(),
                "" => ".".to_owned(),
                _ => base,
            });
        }
    }
    Some(paths)
}

/// The files an oh-my-pi `edit` patch touches: the path of each `[PATH#TAG]` header and the
/// destination of each `MV`. Models wrap a patch in `*** Begin Patch` and `*** End Patch`
/// lines, which oh-my-pi accepts. `None` when a line that is not a body row cannot be read as one
/// of those, so that a patch this reading does not understand goes to the platform.
fn edit_targets(patch: &str) -> Option<Vec<String>> {
    let mut targets = Vec::new();
    for line in patch.lines().map(str::trim) {
        if line.is_empty()
            || line.starts_with('+')
            || matches!(line, "*** Begin Patch" | "*** End Patch")
        {
            continue;
        }
        if let Some(header) = line.strip_prefix('[') {
            let (path, tag) = header.strip_suffix(']')?.rsplit_once('#')?;
            if path.is_empty() || !tag.chars().all(|c| c.is_ascii_hexdigit()) {
                return None;
            }
            targets.push(path.to_owned());
        } else if let Some(destination) = line.strip_prefix("MV") {
            let destination = destination.trim();
            let destination = match destination.strip_prefix('"') {
                Some(quoted) => quoted.strip_suffix('"')?,
                None => destination,
            };
            if destination.is_empty() || destination.contains(['"', '\\']) {
                return None;
            }
            targets.push(destination.to_owned());
        } else if !["PUT", "CUT", "REM"]
            .iter()
            .any(|op| line.split_whitespace().next() == Some(op))
        {
            return None;
        }
    }
    (!targets.is_empty()).then_some(targets)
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
        assert_eq!(keys(&["gremlet", "gremlets", "gremlet2", "grem_x"]), Ok(()));
        let omp = host("omp", &f);
        assert_eq!(
            rule(omp.decide("mcp__gremlet_issue_comment", &json!({}))),
            Some("toolset_server")
        );
        for other in [
            "mcp__gremlets_x",
            "mcp__gremlet_",
            "mcp__gremlet",
            "mcp__connector_gremlet_x",
        ] {
            assert_eq!(omp.decide(other, &json!({})), None, "{other}");
        }
        assert_eq!(
            rule(claude.decide("mcp__gremlet__x__send", &json!({}))),
            Some("toolset_server"),
            "a server keyed gremlet__x would pass for the toolset, so its key is refused"
        );
        for refused in [
            &["gremlet", "gremlet__x"][..],
            &["gremlet", "gremlet_x"],
            &["gremlet", "gremlet-x"],
            &["gremlet", "Gremlet.x"],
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
    fn omp_reads_follow_the_boundary_through_selectors_lists_and_globs() {
        let f = fixture();
        let rules = host("omp", &f);
        let decide = |tool: &str, path: &str| rule(rules.decide(tool, &json!({ "path": path })));
        for inside in [
            path(&f, "src/a.rs"),
            "src/a.rs:50-80".to_owned(),
            "src/a.rs:raw:2-4".to_owned(),
            "in/linked.rs".to_owned(),
            "src".to_owned(),
        ] {
            assert_eq!(
                decide("read", &inside),
                Some("read_in_workspace"),
                "{inside}"
            );
        }
        for (tool, inside) in [
            ("glob", "**/*.rs"),
            ("glob", "src/**/*.md;docs/*.md"),
            ("grep", "src;!**/*.test.ts"),
            ("grep", "src/foo.ts:50-100"),
        ] {
            assert_eq!(
                decide(tool, inside),
                Some("read_in_workspace"),
                "{tool} {inside}"
            );
        }
        assert_eq!(
            rule(rules.decide("glob", &json!({}))),
            Some("read_in_workspace")
        );
        assert_eq!(
            rule(rules.decide("grep", &json!({"pattern": "x"}))),
            Some("read_in_workspace")
        );
        let elsewhere = f.elsewhere.display().to_string();
        for (tool, outside) in [
            ("read", "/etc/hosts".to_owned()),
            ("read", "/etc/hosts:1-5".to_owned()),
            ("read", "../elsewhere/x.txt".to_owned()),
            ("read", "out/x.txt".to_owned()),
            ("read", "x:/../../../../etc/hosts".to_owned()),
            ("glob", format!("{elsewhere}/*.rs")),
            ("glob", "src/*.rs;/etc/*".to_owned()),
            ("grep", "src;../elsewhere".to_owned()),
            ("grep", "/*".to_owned()),
        ] {
            assert_eq!(
                decide(tool, &outside),
                Some("outside_workspace"),
                "{tool} {outside}"
            );
        }
        assert_eq!(decide("read", "help://eval/helpers"), Some("harness_docs"));
        assert_eq!(
            decide("read", "help://read/sources:1-20"),
            Some("harness_docs")
        );
        assert_eq!(decide("glob", "help://*"), None);
        for (tool, unjudged) in [
            ("read", "https://example.com/"),
            ("read", "help://read/sources;/etc/hosts"),
            ("read", "skill://x"),
            ("read", "~/.ssh/config"),
            ("glob", "local://*.md"),
            ("glob", "src/*/../../../etc/*"),
            ("grep", "src;~/notes"),
        ] {
            assert_eq!(decide(tool, unjudged), None, "{tool} {unjudged}");
        }
        assert_eq!(rules.decide("read", &json!({})), None);
    }

    #[test]
    fn omp_writes_and_patches_are_judged_by_every_file_they_touch() {
        let f = fixture();
        let rules = host("omp", &f);
        let write =
            |path: &str| rule(rules.decide("write", &json!({ "path": path, "content": "x" })));
        assert_eq!(write("src/new.txt"), Some("write_in_workspace"));
        assert_eq!(write(&path(&f, "src/new.txt")), Some("write_in_workspace"));
        assert_eq!(write("../elsewhere/x.txt"), Some("outside_workspace"));
        assert_eq!(write("out/x.txt"), Some("outside_workspace"));
        assert_eq!(write("~/x.txt"), None);
        let edit = |patch: &str| rule(rules.decide("edit", &json!({ "input": patch })));
        assert_eq!(
            edit("[src/a.rs#1A2B]\nPUT 1*:\n+fn a() {}\n[src/b.md#3C4D]\nPUT >2:\n+- [x] task\n"),
            Some("write_in_workspace")
        );
        assert_eq!(
            edit("[src/a.rs#1A2B]\nCUT 1* @fn\n[src/b.rs#3C4D]\nPUT <1 @fn\nREM\n"),
            Some("write_in_workspace")
        );
        assert_eq!(
            edit("*** Begin Patch\n[src/a.rs#E707]\nPUT >2:\n+again\n*** End Patch\n"),
            Some("write_in_workspace")
        );
        assert_eq!(
            edit("*** Begin Patch\n[../elsewhere/a.rs#E707]\nPUT >2:\n+x\n*** End Patch\n"),
            Some("outside_workspace")
        );
        assert_eq!(
            edit("[src/a.rs#1A2B]\nMV \"src/new name.rs\"\n"),
            Some("write_in_workspace")
        );
        assert_eq!(
            edit("[src/a.rs#1A2B]\nMV ../elsewhere/a.rs\n"),
            Some("outside_workspace")
        );
        assert_eq!(
            edit("[src/a.rs#1A2B]\nPUT 1*:\n+x\n[/etc/hosts#3C4D]\nPUT 1*:\n+x\n"),
            Some("outside_workspace")
        );
        for unread in [
            "",
            "PUT 1*:\n+x\n",
            "[src/a.rs]\nPUT 1*:\n+x\n",
            "[src/a.rs#XYZW]\nPUT 1*:\n+x\n",
            "[src/a.rs#1A2B]\nCOPY /etc/hosts\n",
            "[src/a.rs#1A2B]\nMV \"unterminated\n",
            "[src/a.rs#1A2B]\n[unclosed\n",
        ] {
            assert_eq!(edit(unread), None, "{unread:?}");
        }
    }

    #[test]
    fn omp_shell_and_coordination_tools_are_allowed() {
        let f = fixture();
        let rules = host("omp", &f);
        for tool in ["bash", "eval"] {
            assert_eq!(
                rule(rules.decide(tool, &json!({"command": "git commit -m x"}))),
                Some("shell_on_personal_worker"),
                "{tool}"
            );
        }
        for tool in ["task", "todo", "wait"] {
            assert_eq!(
                rule(rules.decide(tool, &json!({}))),
                Some("coordination_tool"),
                "{tool}"
            );
        }
    }

    #[test]
    fn a_decision_records_what_was_judged_and_never_the_rest_of_the_input() {
        let f = fixture();
        let claude = host("claude-code", &f);
        assert_eq!(
            claude.target("Write", &json!({"file_path": "a.txt", "content": "SECRET"})),
            Some(json!({"paths": ["a.txt"]}))
        );
        assert_eq!(
            claude.target(
                "Bash",
                &json!({"command": "git status", "description": "x"})
            ),
            Some(json!({"command": "git status"}))
        );
        let long = "x".repeat(COMMAND_LIMIT + 5);
        let cut = claude.target("Bash", &json!({ "command": long })).unwrap();
        assert_eq!(cut["truncated"], true);
        assert_eq!(
            cut["command"].as_str().unwrap().chars().count(),
            COMMAND_LIMIT
        );
        assert_eq!(
            claude.target("mcp__gremlet__comment_add", &json!({"body": "SECRET"})),
            Some(json!({"server": "gremlet", "tool": "comment_add"}))
        );
        assert_eq!(claude.target("WebFetch", &json!({"url": "x"})), None);
        let codex = host("codex", &f);
        assert_eq!(
            codex.target(
                "shell",
                &json!({"command": ["git", "commit"], "cwd": "/ws"})
            ),
            Some(json!({"command": "git commit", "cwd": "/ws"}))
        );
        assert_eq!(
            codex.target(
                "apply_patch",
                &json!({"paths": ["a", "b"], "patch": "SECRET"})
            ),
            Some(json!({"paths": ["a", "b"]}))
        );
        assert_eq!(
            codex.target("mcp:gremlet", &json!({"message": "SECRET"})),
            Some(json!({"server": "gremlet"}))
        );
        let omp = host("omp", &f);
        assert_eq!(
            omp.target("write", &json!({"path": "a.txt", "content": "SECRET"})),
            Some(json!({"paths": ["a.txt"]}))
        );
        assert_eq!(
            omp.target("grep", &json!({"pattern": "SECRET", "path": "src; docs"})),
            Some(json!({"paths": ["src", "docs"]}))
        );
        assert_eq!(
            omp.target(
                "edit",
                &json!({"input": "[a.rs#1A2B]\nPUT 1*:\n+SECRET\nMV b.rs\n"})
            ),
            Some(json!({"paths": ["a.rs", "b.rs"]}))
        );
        assert_eq!(
            omp.target(
                "bash",
                &json!({"command": "ls", "cwd": "src", "timeout": 5})
            ),
            Some(json!({"command": "ls", "cwd": "src"}))
        );
        assert_eq!(
            omp.target("mcp__gremlet_issue_comment", &json!({"body": "SECRET"})),
            Some(json!({"server": "gremlet", "tool": "issue_comment"}))
        );
        assert_eq!(omp.target("web_search", &json!({"query": "SECRET"})), None);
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
        for unknown in ["web_search", "ast_edit", "browser", "mcp__connector_send"] {
            assert_eq!(
                host("omp", &f).decide(unknown, &json!({})),
                None,
                "{unknown}"
            );
        }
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
        let started = Rules::new("claude-code", &paths, isolation, "gremlet")
            .starting_in(paths.inside.join("app"));
        for (path, expected) in [
            ("../notes.md", "write_in_workspace"),
            ("src/lib.rs", "write_in_workspace"),
            ("../../etc/passwd", "outside_workspace"),
        ] {
            assert_eq!(
                rule(started.decide("Write", &json!({ "file_path": path }))),
                Some(expected),
                "a relative path is taken from where the harness starts: {path}"
            );
        }
        assert_eq!(
            rule(claude.decide("Write", &json!({ "file_path": "../notes.md" }))),
            Some("outside_workspace")
        );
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
        let text = super::super::workspace::checkouts_text(
            &spec,
            &paths.outside,
            Path::new("app"),
            &v1::TeamSnapshot {
                repo_access: "write".into(),
                ..Default::default()
            },
            &v1::AgentSpec::default(),
        )
        .unwrap();
        assert!(
            text.contains("one checkout, `app/` under the workspace root"),
            "{text}"
        );
        assert!(
            text.contains("- `./`: the repository app, on the branch `gremlet/ws-1`"),
            "{text}"
        );
        assert!(
            !text.contains(&paths.outside.display().to_string()),
            "{text}"
        );
    }
}
