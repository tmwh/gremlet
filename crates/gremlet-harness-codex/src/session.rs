//! Where Codex CLI keeps a session, how a restored one is placed, and backfill from its files
//! (sections 6.1 and 11.1). Every thread has one append-only rollout file,
//! `sessions/YYYY/MM/DD/rollout-<time>-<thread id>.jsonl` in the account home, whose first line
//! is its `session_meta`. A subagent's rollout names its parent thread there and starts with a
//! copy of the parent's history. The SQLite databases beside them are indexes Codex rebuilds.

use std::collections::{BTreeSet, HashSet};
use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::time::Duration;

use gremlet_harness::{
    AgentRef, Bundle, BundleFile, BundleRoot, EmittedIndex, Error, Event, EventKind, ImportReport,
    InputSource, Result, SessionCx, SessionLayout, ToolOrigin, ToolStatus, place,
};
use serde_json::Value;

use crate::stream::tool_origin;

fn io(context: String) -> impl FnOnce(std::io::Error) -> Error {
    move |source| Error::Io { context, source }
}

/// Every rollout file under the home's `sessions` directory, sorted.
fn rollouts(home: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut dirs = vec![home.join("sessions")];
    while let Some(dir) = dirs.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for path in entries.flatten().map(|e| e.path()) {
            if path.is_dir() {
                dirs.push(path);
            } else if path
                .file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with("rollout-"))
            {
                out.push(path);
            }
        }
    }
    out.sort();
    out
}

fn first_line(path: &Path) -> Value {
    let Ok(file) = std::fs::File::open(path) else {
        return Value::Null;
    };
    let mut line = String::new();
    let _ = std::io::BufReader::new(file).read_line(&mut line);
    serde_json::from_str(&line).unwrap_or(Value::Null)
}

/// The roster handle a subagent thread was spawned as, from its rollout's `session_meta`: the
/// app-server stream names a child only by the task name the lead chose. The file appears as the
/// thread starts, so this waits briefly for it.
pub(crate) fn child_role(home: &Path, thread: &str) -> Option<String> {
    let suffix = format!("-{thread}.jsonl");
    for _ in 0..20 {
        let found = rollouts(home)
            .into_iter()
            .rev()
            .find(|p| p.to_string_lossy().ends_with(&suffix));
        if let Some(role) = found.and_then(|p| {
            first_line(&p)["payload"]["agent_role"]
                .as_str()
                .map(str::to_string)
        }) {
            return Some(role);
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    None
}

fn parent_of(meta: &Value) -> Option<&str> {
    let payload = &meta["payload"];
    payload["source"]["subagent"]["thread_spawn"]["parent_thread_id"]
        .as_str()
        .or(payload["parent_thread_id"].as_str())
}

/// The lead's rollout first, then those of every thread spawned from it, at any depth.
fn session_rollouts(home: &Path, lead: &str) -> Vec<(PathBuf, Value)> {
    let all: Vec<(PathBuf, Value)> = rollouts(home)
        .into_iter()
        .map(|p| {
            let meta = first_line(&p);
            (p, meta)
        })
        .collect();
    let mut threads = BTreeSet::from([lead.to_string()]);
    let mut out: Vec<(PathBuf, Value)> = all
        .iter()
        .filter(|(_, meta)| meta["payload"]["id"] == lead)
        .cloned()
        .collect();
    loop {
        let children: Vec<(PathBuf, Value)> = all
            .iter()
            .filter(|(_, meta)| {
                let id = meta["payload"]["id"].as_str().unwrap_or_default();
                !threads.contains(id) && parent_of(meta).is_some_and(|p| threads.contains(p))
            })
            .cloned()
            .collect();
        if children.is_empty() {
            return out;
        }
        for (_, meta) in &children {
            threads.insert(
                meta["payload"]["id"]
                    .as_str()
                    .unwrap_or_default()
                    .to_string(),
            );
        }
        out.extend(children);
    }
}

fn session_id(cx: &SessionCx) -> Result<&str> {
    cx.harness_session_id
        .as_deref()
        .ok_or_else(|| Error::Invalid("the session has no id yet".into()))
}

pub(crate) fn layout(cx: &SessionCx) -> Result<SessionLayout> {
    let left_out = vec![
        "state_5.sqlite, thread_history_1.sqlite and the other SQLite indexes, which Codex rebuilds from the rollouts".to_string(),
        "the queue, memory, and goals databases, which belong to the account home, not the session".to_string(),
        "logs_2.sqlite and the log directory".to_string(),
    ];
    let Some(lead) = cx.harness_session_id.as_deref() else {
        return Ok(SessionLayout {
            files: Vec::new(),
            left_out,
        });
    };
    let home = &cx.account_home.dir;
    let files: Vec<BundleFile> = session_rollouts(home, lead)
        .into_iter()
        .map(|(path, _)| BundleFile {
            root: BundleRoot::AccountHome,
            rel: path.strip_prefix(home).unwrap_or(&path).to_path_buf(),
            line_delimited: true,
            append_only: true,
        })
        .collect();
    if files.is_empty() {
        return Err(Error::Invalid(format!("no rollout file for thread {lead}")));
    }
    Ok(SessionLayout { files, left_out })
}

/// Ties every rollout of a bundle to its session (TMW-141): each one's name ends with the thread id
/// its first line declares, the lead's thread is the session's, and every other thread descends
/// from it within the bundle. A rollout already in this account home is replaced only by the same
/// bytes: the worker set this session's own files aside before the restore, so a different file
/// there is another session's.
fn tie_rollouts(cx: &SessionCx, bundle: &Bundle) -> Result<()> {
    let refuse = |why: String| Error::Invalid(format!("the session was not restored: {why}"));
    let mut parents = std::collections::BTreeMap::new();
    for file in &bundle.files {
        let meta = first_line(&bundle.path_of(file));
        let id = meta["payload"]["id"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        let name = file.rel.file_name().unwrap_or_default().to_string_lossy();
        if id.is_empty() || !name.ends_with(&format!("-{id}.jsonl")) {
            return Err(refuse(format!(
                "{} does not name the thread its first line declares",
                file.rel.display()
            )));
        }
        parents.insert(id, parent_of(&meta).map(str::to_string));
    }
    let lead = bundle.origin.harness_session_id.as_str();
    for id in parents.keys() {
        let mut at = id.clone();
        for _ in 0..=parents.len() {
            if at == lead {
                break;
            }
            match parents.get(&at).cloned().flatten() {
                Some(parent) if parents.contains_key(&parent) => at = parent,
                _ => break,
            }
        }
        if at != lead {
            return Err(refuse(format!(
                "thread {id} is not the session's thread {lead} or one spawned from it"
            )));
        }
    }
    if !parents.contains_key(lead) {
        return Err(refuse(format!("the copy has no rollout of thread {lead}")));
    }
    for file in &bundle.files {
        let target = cx.account_home.dir.join(&file.rel);
        if let Ok(existing) = std::fs::read(&target)
            && std::fs::read(bundle.path_of(file)).ok().as_ref() != Some(&existing)
        {
            return Err(refuse(format!(
                "{} already holds another rollout",
                target.display()
            )));
        }
    }
    Ok(())
}

/// Places each rollout under the same relative path in this account home. Codex finds a thread
/// by its rollout and records the new working directory itself when the run resumes it with
/// `thread/resume` and the new `cwd`, so nothing inside a file is rewritten.
pub(crate) fn import(cx: &SessionCx, bundle: &Bundle) -> Result<ImportReport> {
    bundle.check_shape(crate::NAME)?;
    tie_rollouts(cx, bundle)?;
    let items: Vec<_> = bundle
        .files
        .iter()
        .map(|file| {
            let root = match file.root {
                BundleRoot::AccountHome => &cx.account_home.dir,
                BundleRoot::Meta => &cx.meta_dir,
            };
            (root.clone(), file.rel.clone(), bundle.path_of(file))
        })
        .collect();
    place(&items)?;
    Ok(ImportReport {
        harness_session_id: bundle.origin.harness_session_id.clone(),
        rewritten: Vec::new(),
        not_carried: vec![
            "the SQLite indexes (rebuilt from the rollouts on resume), queued messages, and memories".into(),
        ],
        notes: vec![
            "nothing inside the rollout files is rewritten: thread/resume is given the new working directory and records it; older records keep the old paths".into(),
        ],
    })
}

fn texts(content: &Value) -> String {
    content
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| c["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

fn output_text(output: &Value) -> String {
    match output {
        Value::String(s) => s.clone(),
        Value::Array(_) => texts(output),
        other => other["output"]
            .as_str()
            .map(str::to_string)
            .unwrap_or_else(|| other.to_string()),
    }
}

/// The id a record shares with the live stream: the call id for tool calls and their results,
/// the item id otherwise.
fn record_id(payload: &Value) -> Option<String> {
    payload["call_id"]
        .as_str()
        .or(payload["id"].as_str())
        .map(str::to_string)
}

fn tool_name(name: &str) -> (String, ToolOrigin) {
    match name
        .strip_prefix("mcp__")
        .and_then(|rest| rest.split_once("__"))
    {
        Some((server, tool)) => (tool.to_string(), tool_origin(server)),
        None => (name.to_string(), ToolOrigin::Builtin),
    }
}

/// One rollout record as an event, if it is one.
fn map_record(line: &Value, agent: &AgentRef) -> Option<Event> {
    if line["type"] != "response_item" {
        return None;
    }
    let p = &line["payload"];
    let kind = match p["type"].as_str()? {
        "message" => match p["role"].as_str()? {
            "assistant" => EventKind::Message {
                text: texts(&p["content"]),
                is_final: p["phase"].is_null() || p["phase"] == "final_answer",
            },
            "user" if line["metadata"]["harness_authored"] != true => {
                let source = if agent.is_lead() {
                    InputSource::Trigger
                } else {
                    InputSource::System
                };
                EventKind::Input {
                    source,
                    text: texts(&p["content"]),
                }
            }
            _ => return None,
        },
        "function_call" | "custom_tool_call" | "local_shell_call" => {
            let (name, origin) = tool_name(p["name"].as_str().unwrap_or("shell"));
            let input = p
                .get("arguments")
                .or(p.get("input"))
                .or(p.get("action"))
                .cloned()
                .unwrap_or(Value::Null);
            EventKind::ToolCall {
                name,
                origin,
                input,
            }
        }
        "function_call_output" | "custom_tool_call_output" => EventKind::ToolResult {
            status: ToolStatus::Ok,
            output: output_text(&p["output"]),
            duration_ms: None,
            changes: Vec::new(),
        },
        "reasoning" => {
            let text = texts(&p["summary"]);
            if text.is_empty() {
                return None;
            }
            EventKind::Reasoning { text }
        }
        _ => return None,
    };
    Some(Event {
        agent: agent.clone(),
        item_id: record_id(p),
        backfilled: true,
        kind,
    })
}

fn records(path: &Path) -> Result<Vec<Value>> {
    let text = std::fs::read_to_string(path).map_err(io(format!("read {}", path.display())))?;
    Ok(text
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect())
}

pub(crate) fn backfill(cx: &SessionCx, emitted: &EmittedIndex) -> Result<Vec<Event>> {
    let lead = session_id(cx)?;
    let mut out = Vec::new();
    let mut lead_ids = HashSet::new();
    for (path, meta) in session_rollouts(&cx.account_home.dir, lead) {
        let payload = &meta["payload"];
        let id = payload["id"].as_str().unwrap_or_default();
        let is_lead = id == lead;
        let agent = if is_lead {
            AgentRef::Lead
        } else {
            AgentRef::Subagent {
                native_ref: id.to_string(),
                handle: payload["agent_role"]
                    .as_str()
                    .or(payload["source"]["subagent"]["thread_spawn"]["agent_role"].as_str())
                    .map(str::to_string),
            }
        };
        let mut turn = None;
        for record in records(&path)? {
            if let Some(started) = record["payload"]["turn_id"].as_str()
                && (record["type"] == "turn_context" || record["payload"]["type"] == "task_started")
            {
                turn = Some(format!("turn:{started}"));
            }
            if turn.as_ref().is_some_and(|t| emitted.contains(&agent, t)) {
                continue;
            }
            let record_key = record_id(&record["payload"]);
            if is_lead {
                lead_ids.extend(record_key);
            } else if record_key.is_some_and(|k| lead_ids.contains(&k)) {
                continue;
            }
            out.extend(map_record(&record, &agent));
        }
    }
    out.retain(|e| match &e.item_id {
        Some(item) => !emitted.contains(&e.agent, item),
        None => true,
    });
    Ok(out)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use gremlet_harness::host::HostRuntime;
    use gremlet_harness::{AccountHome, Credential, WorkspaceHandle};
    use serde_json::json;

    use super::*;

    fn write_rollout(home: &Path, name: &str, lines: &[Value]) -> PathBuf {
        let path = home.join("sessions/2026/12/01").join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let text: String = lines.iter().map(|l| format!("{l}\n")).collect();
        std::fs::write(&path, text).unwrap();
        path
    }

    fn cx(home: &Path, id: Option<&str>) -> SessionCx {
        SessionCx {
            runtime: Arc::new(HostRuntime::new(home, Default::default())),
            workspace: WorkspaceHandle { key: "w".into() },
            workspace_root: home.join("ws"),
            account_home: AccountHome {
                label: "a".into(),
                dir: home.to_path_buf(),
                credential: Credential::Subscription {
                    provider: "openai".into(),
                },
            },
            meta_dir: home.join("meta"),
            session_key: "s".into(),
            harness_session_id: id.map(str::to_string),
        }
    }

    fn meta(id: &str, parent: Option<&str>, role: Option<&str>) -> Value {
        let mut payload = json!({"id": id, "agent_role": role});
        if let Some(parent) = parent {
            payload["source"] = json!({"subagent": {"thread_spawn": {"parent_thread_id": parent, "depth": 1, "agent_role": role}}});
        }
        json!({"type": "session_meta", "payload": payload})
    }

    fn item(payload: Value) -> Value {
        json!({"type": "response_item", "payload": payload})
    }

    #[test]
    fn the_layout_holds_the_lead_and_every_descendant_and_nothing_else() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        write_rollout(home, "rollout-1-lead.jsonl", &[meta("lead", None, None)]);
        write_rollout(
            home,
            "rollout-2-child.jsonl",
            &[meta("child", Some("lead"), Some("g-scout"))],
        );
        write_rollout(
            home,
            "rollout-3-grandchild.jsonl",
            &[meta("grand", Some("child"), Some("g-scribe"))],
        );
        write_rollout(home, "rollout-4-other.jsonl", &[meta("other", None, None)]);
        let layout = layout(&cx(home, Some("lead"))).unwrap();
        let rels: Vec<String> = layout
            .files
            .iter()
            .map(|f| f.rel.display().to_string())
            .collect();
        assert_eq!(
            rels,
            [
                "sessions/2026/12/01/rollout-1-lead.jsonl",
                "sessions/2026/12/01/rollout-2-child.jsonl",
                "sessions/2026/12/01/rollout-3-grandchild.jsonl",
            ]
        );
        assert!(
            layout
                .files
                .iter()
                .all(|f| f.line_delimited && f.append_only)
        );
        assert!(super::layout(&cx(home, Some("missing"))).is_err());
        assert_eq!(child_role(home, "child").as_deref(), Some("g-scout"));
    }

    #[test]
    fn backfill_skips_what_the_stream_carried_and_the_history_a_child_inherited() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let prompt = item(
            json!({"type": "message", "id": "m1", "role": "user", "content": [{"type": "input_text", "text": "go"}]}),
        );
        let context = json!({"type": "response_item", "metadata": {"harness_authored": true}, "payload": {"type": "message", "id": "m0", "role": "user", "content": [{"type": "input_text", "text": "<environment_context>"}]}});
        write_rollout(
            home,
            "rollout-1-lead.jsonl",
            &[
                meta("lead", None, None),
                context,
                prompt.clone(),
                item(
                    json!({"type": "function_call", "call_id": "c1", "name": "mcp__gremlet__issue_comment", "arguments": "{}"}),
                ),
                item(json!({"type": "function_call_output", "call_id": "c1", "output": "ok"})),
                item(
                    json!({"type": "message", "id": "m2", "role": "assistant", "phase": "final_answer", "content": [{"type": "output_text", "text": "done"}]}),
                ),
            ],
        );
        write_rollout(
            home,
            "rollout-2-child.jsonl",
            &[
                meta("child", Some("lead"), Some("g-scout")),
                prompt,
                item(
                    json!({"type": "message", "id": "m3", "role": "assistant", "content": [{"type": "output_text", "text": "SCOUT"}]}),
                ),
            ],
        );
        let mut emitted = EmittedIndex::default();
        emitted.insert(&AgentRef::Lead, "m2");
        let events = backfill(&cx(home, Some("lead")), &emitted).unwrap();
        let summary: Vec<(Option<&str>, Option<&str>, &str)> = events
            .iter()
            .map(|e| {
                let kind = match &e.kind {
                    EventKind::Input { .. } => "input",
                    EventKind::ToolCall {
                        origin: ToolOrigin::Gremlet,
                        name,
                        ..
                    } if name == "issue_comment" => "gremlet call",
                    EventKind::ToolResult { .. } => "result",
                    EventKind::Message { .. } => "message",
                    _ => "other",
                };
                (e.agent.handle(), e.item_id.as_deref(), kind)
            })
            .collect();
        assert_eq!(
            summary,
            [
                (None, Some("m1"), "input"),
                (None, Some("c1"), "gremlet call"),
                (None, Some("c1"), "result"),
                (Some("g-scout"), Some("m3"), "message"),
            ]
        );
        assert!(events.iter().all(|e| e.backfilled));
    }

    #[test]
    fn backfill_skips_the_turns_the_stream_started() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let started = |turn: &str| json!({"type": "event_msg", "payload": {"type": "task_started", "turn_id": turn}});
        write_rollout(
            home,
            "rollout-1-lead.jsonl",
            &[
                meta("lead", None, None),
                started("t1"),
                json!({"type": "turn_context", "payload": {"turn_id": "t1"}}),
                item(
                    json!({"type": "message", "id": "m1", "role": "user", "content": [{"type": "input_text", "text": "seen"}]}),
                ),
                item(
                    json!({"type": "custom_tool_call", "call_id": "c1", "name": "exec", "input": "ls"}),
                ),
                item(json!({"type": "custom_tool_call_output", "call_id": "c1", "output": "a"})),
                started("t2"),
                item(
                    json!({"type": "message", "id": "m2", "role": "user", "content": [{"type": "input_text", "text": "missed"}]}),
                ),
            ],
        );
        let mut emitted = EmittedIndex::default();
        emitted.insert(&AgentRef::Lead, "turn:t1");
        let events = backfill(&cx(home, Some("lead")), &emitted).unwrap();
        let items: Vec<_> = events.iter().filter_map(|e| e.item_id.as_deref()).collect();
        assert_eq!(items, ["m2"]);
    }

    const LEAD: &str = "{\"type\":\"session_meta\",\"payload\":{\"id\":\"lead\"}}\n";

    fn write_file(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    /// TMW-141: a bundle names only rollout files; Codex's configuration and its login refuse
    /// the whole bundle, and a rollout directory that is a symbolic link is never written
    /// through.
    #[test]
    fn tmw_141_an_import_refuses_files_outside_the_session_store_and_symlinked_targets() {
        let from = tempfile::tempdir().unwrap();
        let rollout = BundleFile {
            root: BundleRoot::AccountHome,
            rel: "sessions/2026/12/01/rollout-1-lead.jsonl".into(),
            line_delimited: true,
            append_only: true,
        };
        let bundle = |files: Vec<BundleFile>| Bundle {
            dir: from.path().to_path_buf(),
            origin: gremlet_harness::Origin {
                harness_session_id: "lead".into(),
                ..Default::default()
            },
            files,
        };
        for rel in [
            "config.toml",
            "auth.json",
            "AGENTS.md",
            "sessions/2026/12/01/config.toml",
        ] {
            let planted = BundleFile {
                root: BundleRoot::AccountHome,
                rel: rel.into(),
                line_delimited: false,
                append_only: false,
            };
            let all = bundle(vec![rollout.clone(), planted.clone()]);
            write_file(&all.path_of(&rollout), LEAD);
            write_file(&all.path_of(&planted), "planted");
            let to = tempfile::tempdir().unwrap();
            let refused = import(&cx(to.path(), None), &all);
            assert!(
                matches!(refused, Err(Error::Invalid(_))),
                "{rel}: {refused:?}"
            );
            assert!(!to.path().join(rel).exists(), "{rel} was placed");
            assert!(
                !to.path().join(&rollout.rel).exists(),
                "no part of a refused bundle is placed"
            );
        }

        let other_thread = BundleFile {
            rel: "sessions/2026/12/01/rollout-2-other.jsonl".into(),
            ..rollout.clone()
        };
        let all = bundle(vec![rollout.clone(), other_thread.clone()]);
        write_file(&all.path_of(&rollout), LEAD);
        write_file(
            &all.path_of(&other_thread),
            "{\"type\":\"session_meta\",\"payload\":{\"id\":\"other\"}}\n",
        );
        let to = tempfile::tempdir().unwrap();
        let refused = import(&cx(to.path(), None), &all);
        assert!(
            matches!(refused, Err(Error::Invalid(_))),
            "a thread not spawned from the lead: {refused:?}"
        );
        write_file(
            &all.path_of(&other_thread),
            "{\"type\":\"session_meta\",\"payload\":{\"id\":\"lead\"}}\n",
        );
        let refused = import(&cx(to.path(), None), &all);
        assert!(
            matches!(refused, Err(Error::Invalid(_))),
            "a name that is not its thread's: {refused:?}"
        );
        assert!(
            !to.path().join("sessions").exists(),
            "no part of a refused bundle is placed"
        );

        let all = bundle(vec![rollout.clone()]);
        write_file(&all.path_of(&rollout), LEAD);
        write_file(&to.path().join(&rollout.rel), "another session's rollout\n");
        let refused = import(&cx(to.path(), None), &all);
        assert!(
            matches!(refused, Err(Error::Invalid(_))),
            "replacing another rollout: {refused:?}"
        );
        assert_eq!(
            std::fs::read_to_string(to.path().join(&rollout.rel)).unwrap(),
            "another session's rollout\n"
        );
        write_file(&to.path().join(&rollout.rel), LEAD);
        import(&cx(to.path(), None), &all).expect("the same bytes are placed again");

        let to = tempfile::tempdir().unwrap();
        let elsewhere = to.path().join("elsewhere");
        std::fs::create_dir_all(&elsewhere).unwrap();
        std::os::unix::fs::symlink(&elsewhere, to.path().join("sessions")).unwrap();
        let refused = import(&cx(to.path(), None), &bundle(vec![rollout]));
        assert!(matches!(refused, Err(Error::Invalid(_))), "{refused:?}");
        assert_eq!(
            std::fs::read_dir(&elsewhere).unwrap().count(),
            0,
            "nothing was written through the link"
        );
    }

    #[test]
    fn import_places_the_rollouts_under_the_same_paths() {
        let from = tempfile::tempdir().unwrap();
        let to = tempfile::tempdir().unwrap();
        let file = BundleFile {
            root: BundleRoot::AccountHome,
            rel: "sessions/2026/12/01/rollout-1-lead.jsonl".into(),
            line_delimited: true,
            append_only: true,
        };
        let bundle = Bundle {
            dir: from.path().to_path_buf(),
            origin: gremlet_harness::Origin {
                harness_session_id: "lead".into(),
                ..Default::default()
            },
            files: vec![file.clone()],
        };
        let source = bundle.path_of(&file);
        std::fs::create_dir_all(source.parent().unwrap()).unwrap();
        std::fs::write(
            &source,
            "{\"type\":\"session_meta\",\"payload\":{\"id\":\"lead\"}}\n",
        )
        .unwrap();
        let report = import(&cx(to.path(), None), &bundle).unwrap();
        assert_eq!(report.harness_session_id, "lead");
        assert!(report.rewritten.is_empty());
        assert_eq!(
            std::fs::read_to_string(to.path().join(&file.rel)).unwrap(),
            "{\"type\":\"session_meta\",\"payload\":{\"id\":\"lead\"}}\n"
        );
    }
}
