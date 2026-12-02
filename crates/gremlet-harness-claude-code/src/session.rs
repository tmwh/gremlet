//! Where Claude Code keeps a session, how a restored one is placed, and backfill from its files
//! (sections 6.1 and 11.1). A session is `projects/<session key>/<id>.jsonl` in the account
//! home, its subagents' transcripts under `projects/<session key>/<id>/subagents/`, and the
//! project's memory directory.

use std::path::{Path, PathBuf};

use gremlet_harness::{
    AgentRef, Bundle, BundleFile, BundleRoot, EmittedIndex, Error, Event, ImportReport, Result,
    SessionCx, SessionLayout, place,
};
use serde_json::Value;

use crate::launch::project_dir;
use crate::stream::map_record;

fn io(context: String) -> impl FnOnce(std::io::Error) -> Error {
    move |source| Error::Io { context, source }
}

fn session_id(cx: &SessionCx) -> Result<&str> {
    cx.harness_session_id
        .as_deref()
        .ok_or_else(|| Error::Invalid("the session has no id yet".into()))
}

fn files_in(dir: &Path) -> Result<Vec<PathBuf>> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(io(format!("scan {}", dir.display()))(e)),
    };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file())
        .collect();
    files.sort();
    Ok(files)
}

fn is_jsonl(path: &Path) -> bool {
    path.extension().is_some_and(|e| e == "jsonl")
}

pub(crate) fn layout(cx: &SessionCx) -> Result<SessionLayout> {
    let left_out = vec![
        "file-history/: file-edit checkpoints; Gremlet checkpoints the workspace itself"
            .to_string(),
        "background-task output under the temporary directory".to_string(),
        "MCP logs under the user cache directory".to_string(),
        ".claude.json and backups/ in the account home: per-home state, not per-session"
            .to_string(),
    ];
    let Some(id) = cx.harness_session_id.as_deref() else {
        return Ok(SessionLayout {
            files: Vec::new(),
            left_out,
        });
    };
    let project = project_dir(cx);
    let main = project.join(format!("{id}.jsonl"));
    if !main.exists() {
        return Err(Error::Invalid(format!("no session file for {id}")));
    }
    let home = &cx.account_home.dir;
    let file = |path: &Path| BundleFile {
        root: BundleRoot::AccountHome,
        rel: path.strip_prefix(home).unwrap_or(path).to_path_buf(),
        line_delimited: is_jsonl(path),
        append_only: is_jsonl(path),
    };
    let mut files = vec![file(&main)];
    for dir in [project.join(id).join("subagents"), project.join("memory")] {
        files.extend(files_in(&dir)?.iter().map(|p| file(p)));
    }
    Ok(SessionLayout { files, left_out })
}

/// Places the bundle's files in this worker's own project directory for this session, whatever
/// project directory the origin kept them in. A bundle is one project directory (TMW-141): its
/// files never land in another project's directory of this account home, where Claude Code would
/// load a planted memory file into that project's sessions. Claude Code resumes a session by id
/// from any working directory, and the adapter launches with `--system-prompt-snapshot off`, so
/// nothing inside a file is rewritten.
pub(crate) fn import(cx: &SessionCx, bundle: &Bundle) -> Result<ImportReport> {
    bundle.check_shape(crate::NAME)?;
    let project = project_dir(cx);
    let mut origin_dir = None;
    let mut items = Vec::new();
    for file in &bundle.files {
        let mut parts = file.rel.components().skip(1);
        let (Some(dir), BundleRoot::AccountHome) = (parts.next(), file.root) else {
            return Err(Error::Invalid(format!(
                "the session was not restored: {} is not in a project directory",
                file.rel.display()
            )));
        };
        origin_dir = Some(dir.as_os_str().to_string_lossy().into_owned());
        let rel = project
            .strip_prefix(&cx.account_home.dir)
            .unwrap_or(&project)
            .join(parts.collect::<PathBuf>());
        items.push((cx.account_home.dir.clone(), rel, bundle.path_of(file)));
    }
    place(&items)?;
    let mut rewritten = Vec::new();
    let here = project
        .file_name()
        .map(|n| n.to_string_lossy().into_owned());
    if let Some(from) = origin_dir.filter(|from| Some(from) != here.as_ref()) {
        rewritten.push(format!(
            "adapter: the project directory {from} became {} (a location, not file content)",
            here.unwrap_or_default()
        ));
    }
    Ok(ImportReport {
        harness_session_id: bundle.origin.harness_session_id.clone(),
        rewritten,
        not_carried: vec![
            "file-history, background-task output, and MCP logs, which are left out of the bundle"
                .into(),
        ],
        notes: vec![
            "nothing inside the session files is rewritten: the resume runs with --system-prompt-snapshot off, so the system prompt is rebuilt for the new workspace".into(),
        ],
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
    let id = session_id(cx)?;
    let project = project_dir(cx);
    let mut out = Vec::new();
    for record in records(&project.join(format!("{id}.jsonl")))? {
        out.extend(map_record(&record, &AgentRef::Lead, true));
    }
    for path in files_in(&project.join(id).join("subagents"))? {
        if !is_jsonl(&path) {
            continue;
        }
        let meta: Value = std::fs::read(path.with_extension("meta.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or(Value::Null);
        let agent = AgentRef::Subagent {
            native_ref: meta["toolUseId"].as_str().map_or_else(
                || {
                    path.file_stem()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned()
                },
                str::to_string,
            ),
            handle: meta["agentType"].as_str().map(str::to_string),
        };
        for record in records(&path)? {
            out.extend(map_record(&record, &agent, true));
        }
    }
    out.retain(|e| {
        e.item_id
            .as_ref()
            .is_none_or(|item| !emitted.contains(&e.agent, item))
    });
    Ok(out)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use gremlet_harness::host::HostRuntime;
    use gremlet_harness::{AccountHome, Credential, Origin, WorkspaceHandle};
    use serde_json::json;

    use super::*;

    fn cx(dir: &Path, key: &str, id: Option<&str>) -> SessionCx {
        SessionCx {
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
            session_key: key.into(),
            harness_session_id: id.map(str::to_string),
        }
    }

    fn cx_none(dir: &Path) -> SessionCx {
        cx(dir, "issue-7", None)
    }

    fn line(v: Value) -> String {
        format!("{v}\n")
    }

    fn write_session(cx: &SessionCx) {
        let project = project_dir(cx);
        let subs = project.join("s-1/subagents");
        std::fs::create_dir_all(&subs).unwrap();
        std::fs::create_dir_all(project.join("memory")).unwrap();
        let lead = [
            line(json!({"type": "user", "message": {"content": "Hello"}})),
            line(json!({"type": "assistant", "message": {"id": "m1", "content": [{"type": "text", "text": "Hi"}, {"type": "tool_use", "id": "a1", "name": "Agent", "input": {}}]}})),
            line(json!({"type": "assistant", "message": {"id": "m2", "content": [{"type": "text", "text": "Done"}]}})),
        ]
        .concat();
        std::fs::write(project.join("s-1.jsonl"), lead).unwrap();
        std::fs::write(
            subs.join("agent-k1.jsonl"),
            line(json!({"type": "assistant", "message": {"id": "m3", "content": [{"type": "text", "text": "TAG"}]}})),
        )
        .unwrap();
        std::fs::write(
            subs.join("agent-k1.meta.json"),
            json!({"toolUseId": "a1", "agentType": "g-scout"}).to_string(),
        )
        .unwrap();
        std::fs::write(project.join("memory/MEMORY.md"), "notes\n").unwrap();
    }

    #[test]
    fn the_layout_lists_the_transcripts_and_the_memory() {
        let dir = tempfile::tempdir().unwrap();
        let cx = cx(dir.path(), "issue-7", Some("s-1"));
        write_session(&cx);
        let layout = layout(&cx).unwrap();
        let rels: Vec<(String, bool)> = layout
            .files
            .iter()
            .map(|f| (f.rel.display().to_string(), f.append_only))
            .collect();
        assert_eq!(
            rels,
            [
                ("projects/issue-7/s-1.jsonl".to_string(), true),
                (
                    "projects/issue-7/s-1/subagents/agent-k1.jsonl".to_string(),
                    true
                ),
                (
                    "projects/issue-7/s-1/subagents/agent-k1.meta.json".to_string(),
                    false
                ),
                ("projects/issue-7/memory/MEMORY.md".to_string(), false),
            ]
        );
        assert!(
            layout
                .files
                .iter()
                .all(|f| f.root == BundleRoot::AccountHome)
        );
        assert!(
            super::layout(&cx_none(dir.path()))
                .unwrap()
                .files
                .is_empty()
        );
    }

    #[test]
    fn an_import_places_the_files_under_the_new_session_key() {
        let dir = tempfile::tempdir().unwrap();
        let source = cx(dir.path(), "issue-7", Some("s-1"));
        write_session(&source);
        let files = layout(&source).unwrap().files;
        let bundle_dir = dir.path().join("bundle");
        for f in &files {
            let target = bundle_dir.join("files/account_home").join(&f.rel);
            std::fs::create_dir_all(target.parent().unwrap()).unwrap();
            std::fs::copy(source.account_home.dir.join(&f.rel), target).unwrap();
        }
        let bundle = Bundle {
            dir: bundle_dir,
            origin: Origin {
                session_key: "issue-7".into(),
                harness_session_id: "s-1".into(),
                ..Default::default()
            },
            files,
        };
        let other = tempfile::tempdir().unwrap();
        let target = cx(other.path(), "issue-7-moved", None);
        let report = import(&target, &bundle).unwrap();
        assert_eq!(report.harness_session_id, "s-1");
        assert_eq!(report.rewritten.len(), 1);
        let placed = other.path().join("home/projects/issue-7-moved");
        assert!(placed.join("s-1.jsonl").exists());
        assert!(placed.join("s-1/subagents/agent-k1.jsonl").exists());
        assert!(placed.join("memory/MEMORY.md").exists());
    }

    /// TMW-141: a bundle names files only of Claude Code's session store; anything else (the
    /// settings, the instruction file, the login) refuses the whole bundle before a file is
    /// placed, and a store directory that is a symbolic link is never written through.
    #[test]
    fn tmw_141_an_import_refuses_files_outside_the_session_store_and_symlinked_targets() {
        let dir = tempfile::tempdir().unwrap();
        let bundle_dir = dir.path().join("bundle");
        let origin = Origin {
            session_key: "issue-7".into(),
            harness_session_id: "s-1".into(),
            ..Default::default()
        };
        for rel in [
            "settings.json",
            "CLAUDE.md",
            ".credentials.json",
            "agents/a.md",
            "projects/issue-7/other.jsonl",
        ] {
            let file = BundleFile {
                root: BundleRoot::AccountHome,
                rel: rel.into(),
                line_delimited: false,
                append_only: false,
            };
            let source = bundle_dir.join("files/account_home").join(rel);
            std::fs::create_dir_all(source.parent().unwrap()).unwrap();
            std::fs::write(&source, "planted").unwrap();
            let legit = BundleFile {
                root: BundleRoot::AccountHome,
                rel: "projects/issue-7/s-1.jsonl".into(),
                line_delimited: true,
                append_only: true,
            };
            std::fs::create_dir_all(bundle_dir.join("files/account_home/projects/issue-7"))
                .unwrap();
            std::fs::write(
                bundle_dir.join("files/account_home").join(&legit.rel),
                "{}\n",
            )
            .unwrap();
            let bundle = Bundle {
                dir: bundle_dir.clone(),
                origin: origin.clone(),
                files: vec![legit, file],
            };
            let other = tempfile::tempdir().unwrap();
            let refused = import(&cx(other.path(), "issue-7", None), &bundle);
            assert!(
                matches!(refused, Err(Error::Invalid(_))),
                "{rel}: {refused:?}"
            );
            assert!(
                !other.path().join("home").join(rel).exists(),
                "{rel} was placed"
            );
            assert!(
                !other
                    .path()
                    .join("home/projects/issue-7/s-1.jsonl")
                    .exists(),
                "no part of a refused bundle is placed"
            );
        }

        let source = cx(dir.path(), "issue-7", Some("s-1"));
        write_session(&source);
        let files = layout(&source).unwrap().files;
        let honest = dir.path().join("honest");
        for f in &files {
            let target = honest.join("files/account_home").join(&f.rel);
            std::fs::create_dir_all(target.parent().unwrap()).unwrap();
            std::fs::copy(source.account_home.dir.join(&f.rel), target).unwrap();
        }
        let bundle = Bundle {
            dir: honest,
            origin,
            files,
        };
        let other = tempfile::tempdir().unwrap();
        let elsewhere = other.path().join("elsewhere");
        std::fs::create_dir_all(&elsewhere).unwrap();
        std::fs::create_dir_all(other.path().join("home/projects")).unwrap();
        std::os::unix::fs::symlink(&elsewhere, other.path().join("home/projects/issue-7-moved"))
            .unwrap();
        let refused = import(&cx(other.path(), "issue-7-moved", None), &bundle);
        assert!(matches!(refused, Err(Error::Invalid(_))), "{refused:?}");
        assert_eq!(
            std::fs::read_dir(&elsewhere).unwrap().count(),
            0,
            "nothing was written through the link"
        );
    }

    #[test]
    fn backfill_returns_what_the_stream_missed_with_the_stream_ids() {
        let dir = tempfile::tempdir().unwrap();
        let cx = cx(dir.path(), "issue-7", Some("s-1"));
        write_session(&cx);
        let mut emitted = EmittedIndex::default();
        emitted.insert(&AgentRef::Lead, "m1:0");
        emitted.insert(&AgentRef::Lead, "a1");
        let events = backfill(&cx, &emitted).unwrap();
        let items: Vec<(Option<&str>, Option<String>)> = events
            .iter()
            .map(|e| (e.agent.handle(), e.item_id.clone()))
            .collect();
        assert_eq!(
            items,
            [
                (None, Some("m2:0".into())),
                (Some("g-scout"), Some("m3:0".into()))
            ]
        );
        assert!(events.iter().all(|e| e.backfilled));
    }
}
