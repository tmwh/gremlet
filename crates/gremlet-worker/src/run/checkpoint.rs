//! Workspace checkpoints (architecture section 6.5, ADR-0012): a shadow git directory next to
//! the workspace, outside it, whose work tree is the workspace root. A checkpoint adds the
//! whole tree to the shadow repository's own index, honouring the workspace's ignore files,
//! writes a commit, and bundles it; the bundle travels in chunks like a session. The agent's own
//! git state is never touched, and git hooks never run.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use gremlet_core::blob::BlobHash;
use gremlet_proto::v1::{self, CheckpointReady};
use tokio::process::Command;

use super::sync::{SessionRemote, SyncError, download, upload_chunks};
use crate::api::CopyAnswer;

/// Files above this size are left out and listed as skipped (section 6.5).
pub const MAX_FILE_BYTES: u64 = 50 * 1024 * 1024;
const REF: &str = "refs/gremlet/checkpoint";

/// One checkpoint taken on this worker, before it is uploaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub bundle: PathBuf,
    pub tree_id: String,
    /// The workspace repository's HEAD when the workspace is a git checkout.
    pub base_ref: String,
    pub skipped: Vec<String>,
}

fn failed(context: &str, output: &std::process::Output) -> SyncError {
    SyncError::Io {
        context: format!(
            "git {context} failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ),
        source: std::io::Error::other("git failed"),
    }
}

/// git on the shadow repository, with the workspace as its work tree, no hooks, no
/// configuration from the user's files, and a fixed identity.
fn shadow(shadow: &Path, root: &Path) -> Command {
    let mut command = Command::new("git");
    command
        .arg("-c")
        .arg("core.hooksPath=/dev/null")
        .arg("-c")
        .arg("core.autocrlf=false")
        .arg("-c")
        .arg("core.fsmonitor=false")
        .arg("--git-dir")
        .arg(shadow)
        .arg("--work-tree")
        .arg(root)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_AUTHOR_NAME", "Gremlet checkpoint")
        .env("GIT_AUTHOR_EMAIL", "checkpoint@gremlet.invalid")
        .env("GIT_COMMITTER_NAME", "Gremlet checkpoint")
        .env("GIT_COMMITTER_EMAIL", "checkpoint@gremlet.invalid")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .current_dir(root)
        .kill_on_drop(true);
    command
}

async fn run<I, S>(dir: &Path, root: &Path, context: &str, args: I) -> Result<String, SyncError>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let output = shadow(dir, root)
        .args(args)
        .output()
        .await
        .map_err(super::sync::io(format!("run git {context}")))?;
    if !output.status.success() {
        return Err(failed(context, &output));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

async fn ensure_shadow(dir: &Path, root: &Path) -> Result<(), SyncError> {
    if dir.join("HEAD").exists() {
        return Ok(());
    }
    std::fs::create_dir_all(dir).map_err(super::sync::io("create the shadow repository"))?;
    let output = Command::new("git")
        .arg("init")
        .arg("--quiet")
        .arg("--bare")
        .arg(dir)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .kill_on_drop(true)
        .output()
        .await
        .map_err(super::sync::io("run git init"))?;
    if !output.status.success() {
        return Err(failed("init", &output));
    }
    run(dir, root, "config", ["config", "core.bare", "false"]).await?;
    Ok(())
}

/// Files of the workspace git would add that are above the size limit.
async fn oversized(dir: &Path, root: &Path) -> Result<Vec<String>, SyncError> {
    let listed = run(
        dir,
        root,
        "ls-files",
        ["ls-files", "-z", "--others", "--exclude-standard"],
    )
    .await?;
    let mut skipped = Vec::new();
    for path in listed.split('\0').filter(|p| !p.is_empty()) {
        let size = std::fs::symlink_metadata(root.join(path)).map_or(0, |m| m.len());
        if size > MAX_FILE_BYTES {
            skipped.push(path.to_owned());
        }
    }
    skipped.sort();
    Ok(skipped)
}

/// Take a checkpoint of the workspace at `root` into the shadow repository `dir`, and write
/// its bundle under `scratch`.
pub async fn take(dir: &Path, root: &Path, scratch: &Path) -> Result<Snapshot, SyncError> {
    ensure_shadow(dir, root).await?;
    run(dir, root, "read-tree", ["read-tree", "--empty"]).await?;
    let skipped = oversized(dir, root).await?;
    let mut exclude = String::new();
    for path in &skipped {
        exclude.push('/');
        for c in path.chars() {
            if matches!(c, '*' | '?' | '[' | '\\' | '!' | '#') {
                exclude.push('\\');
            }
            exclude.push(c);
        }
        exclude.push('\n');
    }
    let info = dir.join("info");
    std::fs::create_dir_all(&info).map_err(super::sync::io("create the shadow info directory"))?;
    std::fs::write(info.join("exclude"), exclude)
        .map_err(super::sync::io("write the shadow excludes"))?;
    run(dir, root, "add", ["add", "--all", "."]).await?;
    let tree_id = run(dir, root, "write-tree", ["write-tree"]).await?;
    let commit = run(
        dir,
        root,
        "commit-tree",
        ["commit-tree", tree_id.as_str(), "-m", "checkpoint"],
    )
    .await?;
    run(
        dir,
        root,
        "update-ref",
        ["update-ref", REF, commit.as_str()],
    )
    .await?;
    std::fs::create_dir_all(scratch).map_err(super::sync::io("create the checkpoint scratch"))?;
    let bundle = scratch.join(format!("checkpoint-{tree_id}.bundle"));
    let _ = std::fs::remove_file(&bundle);
    let bundle_arg = bundle.display().to_string();
    run(
        dir,
        root,
        "bundle",
        ["bundle", "create", "--quiet", bundle_arg.as_str(), REF],
    )
    .await?;
    Ok(Snapshot {
        bundle,
        tree_id,
        base_ref: base_ref(root).await,
        skipped,
    })
}

/// The workspace repository's HEAD, read without running anything of the repository's own.
async fn base_ref(root: &Path) -> String {
    if !root.join(".git").exists() {
        return String::new();
    }
    let output = Command::new("git")
        .arg("-c")
        .arg("core.hooksPath=/dev/null")
        .arg("-C")
        .arg(root)
        .args(["rev-parse", "--verify", "--quiet", "HEAD"])
        .kill_on_drop(true)
        .output()
        .await;
    output
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        .unwrap_or_default()
}

/// Put the checkpoint's tree back over the workspace at `root`: files it held come back as
/// they were, files added since are removed, ignored and oversized files are left alone.
pub async fn restore(
    dir: &Path,
    root: &Path,
    bundle: &Path,
    tree_id: &str,
) -> Result<(), SyncError> {
    std::fs::create_dir_all(root).map_err(super::sync::io("create the workspace root"))?;
    ensure_shadow(dir, root).await?;
    let bundle_arg = bundle.display().to_string();
    let refspec = format!("{REF}:{REF}-restored");
    run(
        dir,
        root,
        "fetch",
        [
            "fetch",
            "--quiet",
            "--force",
            bundle_arg.as_str(),
            refspec.as_str(),
        ],
    )
    .await?;
    let kind = run(dir, root, "cat-file", ["cat-file", "-t", tree_id]).await?;
    if kind != "tree" {
        return Err(SyncError::Corrupt(format!("{tree_id} is not a tree")));
    }
    run(dir, root, "read-tree", ["read-tree", "--empty"]).await?;
    run(dir, root, "add", ["add", "--all", "."]).await?;
    run(
        dir,
        root,
        "read-tree",
        ["read-tree", "--reset", "-u", tree_id],
    )
    .await?;
    Ok(())
}

/// Upload a snapshot's bundle in chunks and record it as the workspace's latest checkpoint.
pub async fn upload(
    remote: &dyn SessionRemote,
    snapshot: &Snapshot,
    mut ready: CheckpointReady,
) -> Result<v1::CheckpointReceipt, SyncError> {
    let bytes = std::fs::read(&snapshot.bundle).map_err(super::sync::io("read the bundle"))?;
    ready.bundle_sha256 = BlobHash::digest(&bytes).as_bytes().to_vec();
    ready.tree_id = snapshot.tree_id.clone();
    ready.base_ref = snapshot.base_ref.clone();
    ready.skipped = snapshot.skipped.clone();
    ready.size = bytes.len() as u64;
    ready.chunks = super::sync::chunk_hashes(&bytes)
        .iter()
        .map(|h| h.as_bytes().to_vec())
        .collect();
    upload_chunks(remote, &bytes).await?;
    for _ in 0..3 {
        match remote.put_checkpoint(&ready).await? {
            CopyAnswer::Accepted(receipt) => return Ok(receipt),
            CopyAnswer::Missing(missing) => {
                for chunk in bytes.chunks(super::sync::CHUNK_BYTES) {
                    let hash = BlobHash::digest(chunk);
                    if missing.contains(&hash) {
                        remote.put_chunk(hash, chunk).await?;
                    }
                }
            }
            CopyAnswer::Stale => return Err(SyncError::Stale),
        }
    }
    Err(SyncError::Incomplete)
}

/// Download a checkpoint's bundle into `scratch`, verified chunk by chunk and as a whole.
pub async fn fetch(
    remote: &dyn SessionRemote,
    workspace_id: &str,
    checkpoint_id: &str,
    scratch: &Path,
) -> Result<(CheckpointReady, PathBuf), SyncError> {
    let ready = remote
        .get_checkpoint(workspace_id, checkpoint_id)
        .await?
        .ok_or(SyncError::Incomplete)?;
    let mut bytes = Vec::new();
    download(remote, &ready.chunks, ready.size, &mut bytes).await?;
    if BlobHash::digest(&bytes).as_bytes().as_slice() != ready.bundle_sha256.as_slice() {
        return Err(SyncError::Corrupt(
            "the bundle does not match its hash".into(),
        ));
    }
    std::fs::create_dir_all(scratch).map_err(super::sync::io("create the checkpoint scratch"))?;
    let path = scratch.join(format!("restore-{checkpoint_id}.bundle"));
    std::fs::write(&path, &bytes).map_err(super::sync::io("write the bundle"))?;
    Ok((ready, path))
}
