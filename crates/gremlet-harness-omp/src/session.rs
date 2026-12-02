//! Where oh-my-pi keeps a session, how a restored one is placed, and backfill from its files
//! (sections 6.1 and 11.1). A session is `<ts>_<id>.jsonl` in the session directory under the
//! meta directory, its artifacts directory beside it (one transcript and one final output per
//! subagent, nested for nested subagents), and the content-addressed blobs in the account home
//! that the transcripts reference. Every transcript's first line is a title slot oh-my-pi
//! rewrites in place, and a move rewrites the header, so no file is append-only.

use std::path::{Path, PathBuf};

use gremlet_harness::{
    AgentRef, Bundle, BundleFile, BundleRoot, EmittedIndex, Error, Event, ImportReport,
    ProcessSpec, Result, SessionCx, SessionLayout, place, sha256_hex,
};
use serde_json::Value;

use crate::launch::{home_env, sessions_dir};
use crate::stream::map_message;

fn io(context: String) -> impl FnOnce(std::io::Error) -> Error {
    move |source| Error::Io { context, source }
}

fn session_id(cx: &SessionCx) -> Result<&str> {
    cx.harness_session_id
        .as_deref()
        .ok_or_else(|| Error::Invalid("the session has no id yet".into()))
}

fn is_jsonl(path: &Path) -> bool {
    path.extension().is_some_and(|e| e == "jsonl")
}

fn hidden(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|n| n.to_string_lossy().starts_with('.'))
}

/// The journal of session `id` in a session directory: `<ts>_<id>.jsonl`.
pub(crate) fn journal(dir: &Path, id: &str) -> Option<PathBuf> {
    let suffix = format!("_{id}.jsonl");
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .find(|p| !hidden(p) && p.to_string_lossy().ends_with(&suffix))
}

/// Every file under `dir`, depth first and sorted, without lock files and other dot files.
fn files_under(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut entries: Vec<PathBuf> = match std::fs::read_dir(dir) {
        Ok(rd) => rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| !hidden(p))
            .collect(),
        Err(_) => return out,
    };
    entries.sort();
    for path in entries {
        if path.is_dir() {
            out.extend(files_under(&path));
        } else {
            out.push(path);
        }
    }
    out
}

/// The blob hashes a transcript references as `blob:sha256:<hash>`.
fn blob_refs(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for part in text.split("blob:sha256:").skip(1) {
        let hash: String = part.chars().take_while(char::is_ascii_hexdigit).collect();
        if hash.len() == 64 && !out.contains(&hash) {
            out.push(hash);
        }
    }
    out
}

pub(crate) fn layout(cx: &SessionCx) -> Result<SessionLayout> {
    let left_out = vec![
        "agent.db in the account home: the login, usage caches, and settings".to_string(),
        "history, title, and model databases in the account home".to_string(),
        "the per-user daemon's cache, session leases, and logs under ~/.omp".to_string(),
        "lock files beside the journal".to_string(),
    ];
    let Some(id) = cx.harness_session_id.as_deref() else {
        return Ok(SessionLayout {
            files: Vec::new(),
            left_out,
        });
    };
    let main = journal(&sessions_dir(cx), id)
        .ok_or_else(|| Error::Invalid(format!("no session file for {id}")))?;
    let meta = |path: &Path| BundleFile {
        root: BundleRoot::Meta,
        rel: path
            .strip_prefix(&cx.meta_dir)
            .unwrap_or(path)
            .to_path_buf(),
        line_delimited: is_jsonl(path),
        append_only: false,
    };
    let mut files = vec![meta(&main)];
    files.extend(
        files_under(&main.with_extension(""))
            .iter()
            .map(|p| meta(p)),
    );
    let mut hashes = Vec::new();
    for file in files.iter().filter(|f| f.line_delimited) {
        let text = std::fs::read_to_string(cx.meta_dir.join(&file.rel)).unwrap_or_default();
        for hash in blob_refs(&text) {
            if !hashes.contains(&hash) {
                hashes.push(hash);
            }
        }
    }
    for hash in hashes {
        let rel = Path::new("blobs").join(&hash);
        if cx.account_home.dir.join(&rel).is_file() {
            files.push(BundleFile {
                root: BundleRoot::AccountHome,
                rel,
                line_delimited: false,
                append_only: false,
            });
        }
    }
    Ok(SessionLayout { files, left_out })
}

async fn read_all(stream: Option<Box<dyn tokio::io::AsyncRead + Send + Unpin>>) -> String {
    let mut out = String::new();
    if let Some(mut stream) = stream {
        let _ = tokio::io::AsyncReadExt::read_to_string(&mut stream, &mut out).await;
    }
    out
}

/// Runs oh-my-pi in the session's workspace and returns its exit code and output.
async fn run(
    program: &Path,
    cx: &SessionCx,
    args: Vec<String>,
) -> Result<(Option<i32>, String, String)> {
    let spec = ProcessSpec {
        program: program.to_path_buf(),
        args,
        env: home_env(&cx.account_home),
        cwd: Some(cx.workspace_root.clone()),
    };
    let mut child = cx.runtime.spawn(&cx.workspace, spec).await?;
    let (out, err) = tokio::join!(read_all(child.take_stdout()), read_all(child.take_stderr()));
    let status = child.wait().await?;
    Ok((status.code, out, err))
}

/// Places a restored bundle with oh-my-pi's own transfer: the files are staged where a session
/// lives, packed, and unpacked with the new working directory, which rewrites the journal's
/// header and appends a model-visible notice of the move. The adapter then moves the journal and
/// its artifacts from the account home's per-directory bucket into the session directory.
pub(crate) async fn import(
    program: &Path,
    cx: &SessionCx,
    bundle: &Bundle,
) -> Result<ImportReport> {
    bundle.check_shape(crate::NAME)?;
    for file in bundle
        .files
        .iter()
        .filter(|f| f.root == BundleRoot::AccountHome)
    {
        let bytes = std::fs::read(bundle.path_of(file))
            .map_err(io(format!("read {}", bundle.path_of(file).display())))?;
        if file
            .rel
            .file_name()
            .is_none_or(|name| *name != *sha256_hex(&bytes))
        {
            return Err(Error::Invalid(format!(
                "the session was not restored: {} does not hold the content its name is the hash of",
                file.rel.display()
            )));
        }
    }
    let staging = cx.meta_dir.join("import-staging");
    let _ = std::fs::remove_dir_all(&staging);
    let mut staged_journal = None;
    let mut items = Vec::new();
    for file in &bundle.files {
        let root = match file.root {
            BundleRoot::AccountHome => &cx.account_home.dir,
            BundleRoot::Meta => &staging,
        };
        let journal_name = format!("_{}.jsonl", bundle.origin.harness_session_id);
        if file.root == BundleRoot::Meta && file.rel.to_string_lossy().ends_with(&journal_name) {
            staged_journal = Some(root.join(&file.rel));
        }
        items.push((root.clone(), file.rel.clone(), bundle.path_of(file)));
    }
    place(&items)?;
    let staged_journal =
        staged_journal.ok_or_else(|| Error::Invalid("the bundle has no session journal".into()))?;
    let tar = cx.meta_dir.join("import.tar");
    let (code, out, err) = run(
        program,
        cx,
        vec![
            "session".into(),
            "pack".into(),
            staged_journal.display().to_string(),
            tar.display().to_string(),
        ],
    )
    .await?;
    if code != Some(0) {
        return Err(Error::Protocol(format!(
            "omp session pack failed: {} {}",
            out.trim(),
            err.trim()
        )));
    }
    let (code, out, err) = run(
        program,
        cx,
        vec![
            "session".into(),
            "unpack".into(),
            tar.display().to_string(),
            "--cwd".into(),
            cx.workspace_root.display().to_string(),
        ],
    )
    .await?;
    let _ = std::fs::remove_dir_all(&staging);
    let _ = std::fs::remove_file(&tar);
    if code != Some(0) {
        return Err(Error::Protocol(format!(
            "omp session unpack failed: {} {}",
            out.trim(),
            err.trim()
        )));
    }
    let unpacked = out
        .lines()
        .map(str::trim)
        .filter(|l| l.ends_with(".jsonl"))
        .find_map(|l| l.find('/').map(|i| PathBuf::from(&l[i..])))
        .ok_or_else(|| {
            Error::Protocol(format!("omp session unpack named no session file: {out}"))
        })?;
    let id = unpacked
        .file_stem()
        .and_then(|s| s.to_string_lossy().rsplit('_').next().map(str::to_string))
        .unwrap_or_default();
    if id != bundle.origin.harness_session_id {
        return Err(Error::Protocol(format!(
            "omp session unpack placed session {id}, not {}: a diverged local copy exists",
            bundle.origin.harness_session_id
        )));
    }
    let dir = sessions_dir(cx);
    std::fs::create_dir_all(&dir).map_err(io(format!("create {}", dir.display())))?;
    for from in [unpacked.clone(), unpacked.with_extension("")] {
        if !from.exists() {
            continue;
        }
        let to = dir.join(from.file_name().unwrap_or_default());
        if to.is_dir() {
            std::fs::remove_dir_all(&to).map_err(io(format!("replace {}", to.display())))?;
        }
        std::fs::rename(&from, &to).map_err(io(format!(
            "move {} to {}",
            from.display(),
            to.display()
        )))?;
    }
    if let Some(bucket) = unpacked.parent() {
        let _ = std::fs::remove_dir(bucket);
    }
    Ok(ImportReport {
        harness_session_id: id,
        rewritten: vec![
            format!(
                "omp session unpack: the journal header's working directory became {}, and a model-visible notice of the move from {} was appended",
                cx.workspace_root.display(),
                bundle.origin.workspace_root.display()
            ),
            "adapter: the journal and its artifacts moved from the account home's per-directory bucket into the session directory (a location, not file content)".into(),
        ],
        not_carried: vec![
            "agent.db, the history and title databases, and the daemon's cache, which are left out of the bundle".into(),
        ],
        notes: vec![
            "absolute paths inside earlier tool calls and results are not rewritten; the notice of the move names both roots".into(),
        ],
    })
}

fn records(path: &Path) -> Vec<Value> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

pub(crate) fn backfill(
    cx: &SessionCx,
    emitted: &EmittedIndex,
    servers: &[String],
) -> Result<Vec<Event>> {
    let id = session_id(cx)?;
    let main = journal(&sessions_dir(cx), id)
        .ok_or_else(|| Error::Invalid(format!("no session file for {id}")))?;
    let mut out = Vec::new();
    let read = |path: &Path, agent: &AgentRef, out: &mut Vec<Event>| {
        for record in records(path) {
            if record["type"] == "message" {
                out.extend(map_message(
                    &record["message"],
                    agent,
                    servers,
                    true,
                    &mut Vec::new(),
                ));
            }
        }
    };
    read(&main, &AgentRef::Lead, &mut out);
    for path in files_under(&main.with_extension("")) {
        if !is_jsonl(&path) {
            continue;
        }
        let handle = records(&path)
            .iter()
            .find(|r| r["type"] == "session_init")
            .and_then(|r| r["agent"].as_str().map(str::to_string));
        let agent = AgentRef::Subagent {
            native_ref: path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            handle,
        };
        read(&path, &agent, &mut out);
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
    use gremlet_harness::{AccountHome, Credential, EventKind, WorkspaceHandle};

    use super::*;

    fn cx(dir: &Path, id: Option<&str>) -> SessionCx {
        SessionCx {
            runtime: Arc::new(HostRuntime::new(dir, Default::default())),
            workspace: WorkspaceHandle { key: "w".into() },
            workspace_root: dir.join("ws/w"),
            account_home: AccountHome {
                label: "sub".into(),
                dir: dir.join("home"),
                credential: Credential::Subscription {
                    provider: "openai".into(),
                },
            },
            meta_dir: dir.join("meta"),
            session_key: "issue-7".into(),
            harness_session_id: id.map(str::to_string),
        }
    }

    fn write(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    const HASH: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    fn session(dir: &Path) -> SessionCx {
        let cx = cx(dir, Some("01a2"));
        let sessions = sessions_dir(&cx);
        write(
            &sessions.join("2026-12-01T05-00-00-000Z_01a2.jsonl"),
            &format!(
                "{{\"type\":\"title\"}}\n{{\"type\":\"message\",\"message\":{{\"role\":\"user\",\"timestamp\":1,\"content\":\"see blob:sha256:{HASH}\"}}}}\n{{\"type\":\"message\",\"message\":{{\"role\":\"assistant\",\"timestamp\":2,\"stopReason\":\"stop\",\"content\":[{{\"type\":\"text\",\"text\":\"OK\"}}]}}}}\n"
            ),
        );
        write(
            &sessions.join(".2026-12-01T05-00-00-000Z_01a2.jsonl.lock.os"),
            "",
        );
        write(
            &sessions.join("2026-12-01T05-00-00-000Z_01a2/Scout.jsonl"),
            "{\"type\":\"session_init\",\"agent\":\"g-scout\"}\n{\"type\":\"message\",\"message\":{\"role\":\"assistant\",\"timestamp\":3,\"stopReason\":\"stop\",\"content\":[{\"type\":\"text\",\"text\":\"SCOUT\"}]}}\n",
        );
        write(
            &sessions.join("2026-12-01T05-00-00-000Z_01a2/Scout.md"),
            "SCOUT",
        );
        write(&cx.account_home.dir.join("blobs").join(HASH), "image");
        cx
    }

    #[test]
    fn the_layout_is_the_journal_its_artifacts_and_its_blobs() {
        let dir = tempfile::tempdir().unwrap();
        let cx = session(dir.path());
        let layout = layout(&cx).unwrap();
        let rels: Vec<String> = layout
            .files
            .iter()
            .map(|f| f.rel.display().to_string())
            .collect();
        assert_eq!(
            rels,
            [
                "omp-sessions/2026-12-01T05-00-00-000Z_01a2.jsonl".to_string(),
                "omp-sessions/2026-12-01T05-00-00-000Z_01a2/Scout.jsonl".into(),
                "omp-sessions/2026-12-01T05-00-00-000Z_01a2/Scout.md".into(),
                format!("blobs/{HASH}"),
            ]
        );
        assert!(layout.files.iter().all(|f| !f.append_only));
        assert_eq!(layout.files[3].root, BundleRoot::AccountHome);
        assert!(!layout.files[2].line_delimited);
    }

    /// TMW-141: a bundle names only the journal, its artifacts, and the blobs; oh-my-pi's login
    /// database and anything outside the session directory refuse the whole bundle before
    /// anything is placed or oh-my-pi runs, and a blob directory that is a symbolic link is
    /// never written through.
    #[tokio::test]
    async fn tmw_141_an_import_refuses_files_outside_the_session_store_and_symlinked_targets() {
        let dir = tempfile::tempdir().unwrap();
        let source = session(dir.path());
        let files = layout(&source).unwrap().files;
        let bundle_dir = dir.path().join("bundle");
        let bundle = |files: Vec<BundleFile>| Bundle {
            dir: bundle_dir.clone(),
            origin: gremlet_harness::Origin {
                harness_session_id: "01a2".into(),
                ..Default::default()
            },
            files,
        };
        let program = dir.path().join("no-omp-here");
        for (root, rel) in [
            (BundleRoot::AccountHome, "agent.db"),
            (BundleRoot::AccountHome, "config.yml"),
            (
                BundleRoot::Meta,
                "omp-sessions/2026-12-01T05-00-00-000Z_other.jsonl",
            ),
            (BundleRoot::Meta, "home/.bashrc"),
        ] {
            let planted = BundleFile {
                root,
                rel: rel.into(),
                line_delimited: false,
                append_only: false,
            };
            let mut all = files.clone();
            all.push(planted);
            let all = bundle(all);
            for file in &all.files {
                write(&all.path_of(file), "planted");
            }
            let to = tempfile::tempdir().unwrap();
            let target = cx(to.path(), None);
            let refused = import(&program, &target, &all).await;
            assert!(
                matches!(refused, Err(Error::Invalid(_))),
                "{rel}: {refused:?}"
            );
            assert!(
                !target.account_home.dir.join(rel).exists(),
                "{rel} was placed"
            );
            assert!(
                !target.account_home.dir.join("blobs").exists(),
                "no part of a refused bundle is placed"
            );
            assert!(
                !target.meta_dir.join("import-staging").exists(),
                "no part of a refused bundle is staged"
            );
        }

        let to = tempfile::tempdir().unwrap();
        let target = cx(to.path(), None);
        let elsewhere = to.path().join("elsewhere");
        std::fs::create_dir_all(&elsewhere).unwrap();
        std::fs::create_dir_all(&target.account_home.dir).unwrap();
        std::os::unix::fs::symlink(&elsewhere, target.account_home.dir.join("blobs")).unwrap();
        let all = bundle(files);
        for file in &all.files {
            write(&all.path_of(file), "x");
        }
        let refused = import(&program, &target, &all).await;
        assert!(matches!(refused, Err(Error::Invalid(_))), "{refused:?}");
        assert_eq!(
            std::fs::read_dir(&elsewhere).unwrap().count(),
            0,
            "nothing was written through the link"
        );
    }

    #[test]
    fn backfill_returns_what_the_stream_did_not_carry_attributed_by_transcript() {
        let dir = tempfile::tempdir().unwrap();
        let cx = session(dir.path());
        let mut emitted = EmittedIndex::default();
        emitted.insert(&AgentRef::Lead, "assistant:2:0");
        let events = backfill(&cx, &emitted, &[]).unwrap();
        assert_eq!(events.len(), 2, "{events:?}");
        assert!(matches!(&events[0].kind, EventKind::Input { .. }));
        assert_eq!(events[1].agent.handle(), Some("g-scout"));
        assert!(matches!(&events[1].kind, EventKind::Message { text, .. } if text == "SCOUT"));
        assert!(events.iter().all(|e| e.backfilled));
    }
}
