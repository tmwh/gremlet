//! Session sync (architecture sections 6.2 to 6.4): the session bundle the adapter's layout
//! names, cut into 1 MiB chunks, uploaded through the blob endpoints, and described by a
//! manifest the platform stores as the session's current copy; and the way back, from the
//! platform's current copy through the adapter's import.

use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use ed25519_dalek::SigningKey;
use gremlet_core::blob::BlobHash;
use gremlet_core::session_shape::{self, SessionRoot};
use gremlet_harness::{
    Bundle, BundleFile, BundleRoot, HarnessAdapter, ImportReport, Origin, SessionCx,
};
use gremlet_proto::v1::{
    self, CheckpointReady, CheckpointReceipt, SessionDivergence, SessionFile, SessionManifest,
    SessionOrigin,
};
use serde::{Deserialize, Serialize};
use tokio::sync::{Mutex, Notify};
use tokio_util::sync::CancellationToken;

use crate::api::{Api, ApiError, CopyAnswer};
use crate::state::WorkerState;

/// The size of every chunk but a file's last (section 6.2).
pub const CHUNK_BYTES: usize = 1024 * 1024;
/// Live syncs during a run are at most this frequent (section 6.2).
const DEBOUNCE: Duration = Duration::from_secs(2);
/// How often a refused manifest is sent again after uploading what the platform lacks.
const MISSING_ROUNDS: usize = 3;

/// Why a session or checkpoint could not be synced or restored.
#[derive(Debug, thiserror::Error)]
pub enum SyncError {
    #[error("the platform could not be reached: {0}")]
    Remote(#[from] ApiError),
    #[error("{context}: {source}")]
    Io {
        context: String,
        #[source]
        source: std::io::Error,
    },
    /// This worker no longer holds the attempt or the workspace, or a newer copy is current.
    #[error("the platform holds a newer copy, or this worker no longer holds the attempt")]
    Stale,
    /// A downloaded copy does not match what its manifest says.
    #[error("the platform's copy is corrupt: {0}")]
    Corrupt(String),
    #[error("the platform did not store every chunk the copy lists")]
    Incomplete,
    /// The copy lists a file outside its harness's session store; nothing of it was written.
    #[error("the platform's copy was refused: {0}")]
    Refused(String),
    /// A checkpoint cannot be restored on this worker; nothing was changed.
    #[error("the checkpoint cannot be restored: {0}")]
    Unrestorable(String),
    #[error("the adapter failed: {0}")]
    Adapter(#[from] gremlet_harness::Error),
}

impl SyncError {
    /// Whether the platform's copy of a session can never be resumed on this worker, however
    /// often the restore is tried: the copy itself is wrong, or the harness refused it. Any
    /// other failure may pass, and says nothing about the copy.
    fn copy_cannot_resume(&self) -> bool {
        matches!(self, Self::Corrupt(_) | Self::Refused(_) | Self::Adapter(_))
    }
}

pub(crate) fn io(context: impl Into<String>) -> impl FnOnce(std::io::Error) -> SyncError {
    let context = context.into();
    move |source| SyncError::Io { context, source }
}

/// The platform side of session sync and checkpoints, as the worker sees it.
#[async_trait]
pub trait SessionRemote: Send + Sync {
    /// Whether the platform has the chunk for this worker (its own upload or a granted one).
    async fn has_chunk(&self, hash: BlobHash) -> Result<bool, ApiError>;
    async fn put_chunk(&self, hash: BlobHash, bytes: &[u8]) -> Result<(), ApiError>;
    /// The chunk, verified against its hash and size; `None` without a grant.
    async fn get_chunk(&self, hash: BlobHash, size: usize) -> Result<Option<Vec<u8>>, ApiError>;
    async fn put_manifest(&self, manifest: &SessionManifest) -> Result<CopyAnswer<u64>, ApiError>;
    async fn get_manifest(
        &self,
        session_id: &str,
        run_id: &str,
        attempt: u32,
    ) -> Result<Option<SessionManifest>, ApiError>;
    async fn report_divergence(
        &self,
        session_id: &str,
        report: &SessionDivergence,
    ) -> Result<(), ApiError>;
    async fn put_checkpoint(
        &self,
        checkpoint: &CheckpointReady,
    ) -> Result<CopyAnswer<CheckpointReceipt>, ApiError>;
    async fn get_checkpoint(
        &self,
        workspace_id: &str,
        checkpoint_id: &str,
    ) -> Result<Option<CheckpointReady>, ApiError>;
    /// What a run changed in its workspace (section 6.5). A remote that keeps no changes
    /// accepts and drops them.
    async fn put_changes(&self, changes: &v1::WorkspaceChanges) -> Result<(), ApiError> {
        let _ = changes;
        Ok(())
    }
    /// Content a run's write-back uses, uploaded for the run's attempt even when the platform
    /// already has it, because the write-back takes only content this attempt uploaded (section
    /// 8.8). A remote that keeps no Drives takes nothing.
    async fn put_drive_content(
        &self,
        run_id: &str,
        attempt: u32,
        hash: BlobHash,
        bytes: &[u8],
    ) -> Result<(), ApiError> {
        let _ = (run_id, attempt, hash, bytes);
        Ok(())
    }

    /// What a run changed in its workspace's Drives, written back at its end (section 8.8). A
    /// remote that keeps no Drives accepts them and writes nothing.
    async fn put_drive_changes(
        &self,
        changes: &v1::DriveChanges,
    ) -> Result<v1::DriveChangesResult, ApiError> {
        let _ = changes;
        Ok(v1::DriveChangesResult::default())
    }
}

enum Tokens {
    Fixed(String),
    Signed(Box<Signer>),
}

struct Signer {
    state: WorkerState,
    key: SigningKey,
    cached: Mutex<Option<String>>,
}

/// [`SessionRemote`] over the worker endpoints, with the worker's access token.
pub struct ApiRemote {
    api: Api,
    tokens: Tokens,
}

impl ApiRemote {
    /// Authenticates with the worker's key whenever it needs a token, and again when the
    /// platform no longer accepts the one it has.
    pub fn signed(api: Api, state: WorkerState, key: SigningKey) -> Self {
        Self {
            api,
            tokens: Tokens::Signed(Box::new(Signer {
                state,
                key,
                cached: Mutex::new(None),
            })),
        }
    }

    /// Uses one access token, for tests.
    pub fn with_token(api: Api, token: impl Into<String>) -> Self {
        Self {
            api,
            tokens: Tokens::Fixed(token.into()),
        }
    }

    async fn token(&self, fresh: bool) -> Result<String, ApiError> {
        match &self.tokens {
            Tokens::Fixed(token) => Ok(token.clone()),
            Tokens::Signed(signer) => {
                let mut cached = signer.cached.lock().await;
                if fresh || cached.is_none() {
                    *cached = Some(
                        crate::connection::authenticate(&self.api, &signer.state, &signer.key)
                            .await?,
                    );
                }
                Ok(cached.clone().unwrap_or_default())
            }
        }
    }
}

fn unauthorized<T>(result: &Result<T, ApiError>) -> bool {
    matches!(result, Err(ApiError::Status { status: 401, .. }))
}

/// How long a run's end keeps trying again the uploads the platform answers as busy, all of them
/// together: long enough for every run of a worker that end at once to upload their files a few
/// at a time, however many files each has. An upload outside a run's end gets as long on its
/// own. It stops sooner once the platform answers anything else, as it does when the attempt no
/// longer holds its run.
const BUSY_RETRY_FOR: Duration = Duration::from_secs(10 * 60);

tokio::task_local! {
    /// When the busy retries of the run's end this task is in give up.
    static RUN_END_BUSY_UNTIL: tokio::time::Instant;
}

/// Runs `end`, the uploads and reports a run ends with, under one deadline for every upload in
/// it that the platform answers as busy: [`BUSY_RETRY_FOR`] from now.
pub(crate) async fn with_one_busy_deadline<F: Future>(end: F) -> F::Output {
    RUN_END_BUSY_UNTIL
        .scope(tokio::time::Instant::now() + BUSY_RETRY_FOR, end)
        .await
}

/// The longest wait between two tries of a busy upload.
const BUSY_WAIT_MAX: Duration = Duration::from_secs(5);

/// Calls `call` again while the platform answers it as busy, waiting longer each time, until
/// `retry_for` has passed or the deadline of the run's end it is part of, whichever comes first.
async fn while_busy<T, F, Fut>(retry_for: Duration, mut call: F) -> Result<T, ApiError>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<T, ApiError>>,
{
    let own = tokio::time::Instant::now() + retry_for;
    let deadline = RUN_END_BUSY_UNTIL
        .try_with(|until| own.min(*until))
        .unwrap_or(own);
    let mut wait = Duration::from_millis(250);
    loop {
        let result = call().await;
        let busy = matches!(result, Err(ApiError::Status { status: 429, .. }));
        if !busy || tokio::time::Instant::now() + wait > deadline {
            return result;
        }
        tokio::time::sleep(wait).await;
        wait = (wait * 2).min(BUSY_WAIT_MAX);
    }
}

/// Calls the API with the current token, and once more with a fresh one when it was refused.
macro_rules! authorized {
    ($self:ident, |$token:ident| $call:expr) => {{
        let $token = $self.token(false).await?;
        let result = $call;
        if unauthorized(&result) {
            let $token = $self.token(true).await?;
            $call
        } else {
            result
        }
    }};
}

#[async_trait]
impl SessionRemote for ApiRemote {
    async fn has_chunk(&self, hash: BlobHash) -> Result<bool, ApiError> {
        authorized!(self, |token| self.api.head_blob(&token, hash).await)
    }

    async fn put_chunk(&self, hash: BlobHash, bytes: &[u8]) -> Result<(), ApiError> {
        while_busy(BUSY_RETRY_FOR, || async {
            authorized!(self, |token| self.api.put_blob(&token, hash, bytes).await)
        })
        .await
    }

    async fn get_chunk(&self, hash: BlobHash, size: usize) -> Result<Option<Vec<u8>>, ApiError> {
        authorized!(self, |token| self.api.get_blob(&token, hash, size).await)
    }

    async fn put_manifest(&self, manifest: &SessionManifest) -> Result<CopyAnswer<u64>, ApiError> {
        authorized!(self, |token| self.api.put_manifest(&token, manifest).await)
    }

    async fn get_manifest(
        &self,
        session_id: &str,
        run_id: &str,
        attempt: u32,
    ) -> Result<Option<SessionManifest>, ApiError> {
        authorized!(self, |token| self
            .api
            .get_manifest(&token, session_id, run_id, attempt)
            .await)
    }

    async fn report_divergence(
        &self,
        session_id: &str,
        report: &SessionDivergence,
    ) -> Result<(), ApiError> {
        authorized!(self, |token| self
            .api
            .report_divergence(&token, session_id, report)
            .await)
    }

    async fn put_checkpoint(
        &self,
        checkpoint: &CheckpointReady,
    ) -> Result<CopyAnswer<CheckpointReceipt>, ApiError> {
        authorized!(self, |token| self
            .api
            .put_checkpoint(&token, checkpoint)
            .await)
    }

    async fn get_checkpoint(
        &self,
        workspace_id: &str,
        checkpoint_id: &str,
    ) -> Result<Option<CheckpointReady>, ApiError> {
        authorized!(self, |token| self
            .api
            .get_checkpoint(&token, workspace_id, checkpoint_id)
            .await)
    }

    async fn put_changes(&self, changes: &v1::WorkspaceChanges) -> Result<(), ApiError> {
        authorized!(self, |token| self.api.put_changes(&token, changes).await)
    }

    async fn put_drive_content(
        &self,
        run_id: &str,
        attempt: u32,
        hash: BlobHash,
        bytes: &[u8],
    ) -> Result<(), ApiError> {
        while_busy(BUSY_RETRY_FOR, || async {
            authorized!(self, |token| self
                .api
                .put_drive_content(&token, run_id, attempt, hash, bytes)
                .await)
        })
        .await
    }

    async fn put_drive_changes(
        &self,
        changes: &v1::DriveChanges,
    ) -> Result<v1::DriveChangesResult, ApiError> {
        authorized!(self, |token| self
            .api
            .put_drive_changes(&token, changes)
            .await)
    }
}

/// The run attempt a copy belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub session_id: String,
    pub run_id: String,
    pub attempt: u32,
}

/// What this worker knows about its copy of one session (section 6.3), kept in the session's
/// meta directory.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalState {
    /// The last version this worker uploaded or restored.
    pub version: u64,
    /// False from the start of a run until its copy is acknowledged: the files may hold work
    /// the platform does not have.
    pub synced: bool,
    pub harness_session_id: String,
}

/// This worker gives up the copy of a session it holds for a new session, because the harness
/// refused to resume it: the next sync stores the new session as the version after the one it
/// could not resume.
pub fn give_up_copy(
    meta_dir: &Path,
    session_id: &str,
    platform_version: u64,
) -> Result<(), SyncError> {
    let held = load_state(meta_dir, session_id).map_or(0, |state| state.version);
    save_state(
        meta_dir,
        session_id,
        &LocalState {
            version: held.max(platform_version),
            synced: false,
            harness_session_id: String::new(),
        },
    )
}

/// A resume this worker's harness did not start (section 6.7): the harness session it was
/// asked to resume, and what the launch said. Kept beside the session's state until the worker
/// is handed another harness session for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Unresumed {
    harness_session_id: String,
    reason: String,
}

fn unresumed_path(meta_dir: &Path, session_id: &str) -> PathBuf {
    meta_dir
        .join("sessions")
        .join(format!("{session_id}.unresumed.json"))
}

/// Remembers that the harness did not start when this worker asked it to resume
/// `harness_session_id`, a session this worker does not hold, so that the next attempt here
/// does not ask again.
pub fn note_unresumed(
    meta_dir: &Path,
    session_id: &str,
    harness_session_id: &str,
    reason: &str,
) -> Result<(), SyncError> {
    let path = unresumed_path(meta_dir, session_id);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(io("create the session state directory"))?;
    }
    let note = Unresumed {
        harness_session_id: harness_session_id.to_owned(),
        reason: reason.to_owned(),
    };
    let bytes = serde_json::to_vec(&note).map_err(|e| io("encode the failed resume")(e.into()))?;
    std::fs::write(&path, bytes).map_err(io("write the failed resume"))
}

/// What the launch said when this worker last asked its harness to resume
/// `harness_session_id` and it did not start; None when it has not failed that way.
pub fn unresumed(meta_dir: &Path, session_id: &str, harness_session_id: &str) -> Option<String> {
    let bytes = std::fs::read(unresumed_path(meta_dir, session_id)).ok()?;
    let note: Unresumed = serde_json::from_slice(&bytes).ok()?;
    (note.harness_session_id == harness_session_id).then_some(note.reason)
}

fn state_path(meta_dir: &Path, session_id: &str) -> PathBuf {
    meta_dir.join("sessions").join(format!("{session_id}.json"))
}

pub fn load_state(meta_dir: &Path, session_id: &str) -> Option<LocalState> {
    let bytes = std::fs::read(state_path(meta_dir, session_id)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

pub fn save_state(meta_dir: &Path, session_id: &str, state: &LocalState) -> Result<(), SyncError> {
    let path = state_path(meta_dir, session_id);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(io("create the session state directory"))?;
    }
    let temporary = path.with_extension("json.tmp");
    let bytes = serde_json::to_vec(state).map_err(|e| io("encode the session state")(e.into()))?;
    std::fs::write(&temporary, bytes).map_err(io("write the session state"))?;
    std::fs::rename(&temporary, &path).map_err(io("replace the session state"))
}

/// The content of a file as it is synced: up to its last newline when it is line-delimited.
fn synced_bytes(file: &BundleFile, mut bytes: Vec<u8>) -> Vec<u8> {
    if file.line_delimited {
        let end = bytes.iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1);
        bytes.truncate(end);
    }
    bytes
}

/// The hashes of the 1 MiB chunks of `bytes`, in order.
pub fn chunk_hashes(bytes: &[u8]) -> Vec<BlobHash> {
    bytes.chunks(CHUNK_BYTES).map(BlobHash::digest).collect()
}

/// The size of chunk `index` of a file of `size` bytes.
fn chunk_size(size: u64, index: usize) -> usize {
    let start = (index as u64).saturating_mul(CHUNK_BYTES as u64);
    usize::try_from(size.saturating_sub(start).min(CHUNK_BYTES as u64)).unwrap_or(CHUNK_BYTES)
}

/// Uploads every chunk of `bytes` the platform does not already have. A retry after a lost
/// connection sends only what is still missing.
pub async fn upload_chunks(remote: &dyn SessionRemote, bytes: &[u8]) -> Result<(), SyncError> {
    for chunk in bytes.chunks(CHUNK_BYTES) {
        let hash = BlobHash::digest(chunk);
        if !remote.has_chunk(hash).await? {
            remote.put_chunk(hash, chunk).await?;
        }
    }
    Ok(())
}

async fn upload_listed(
    remote: &dyn SessionRemote,
    contents: &[Vec<u8>],
    missing: &[BlobHash],
) -> Result<(), SyncError> {
    for content in contents {
        for chunk in content.chunks(CHUNK_BYTES) {
            let hash = BlobHash::digest(chunk);
            if missing.contains(&hash) {
                remote.put_chunk(hash, chunk).await?;
            }
        }
    }
    Ok(())
}

fn root_of(root: BundleRoot) -> v1::BundleRoot {
    match root {
        BundleRoot::AccountHome => v1::BundleRoot::AccountHome,
        BundleRoot::Meta => v1::BundleRoot::Meta,
    }
}

fn origin(adapter: &dyn HarnessAdapter, cx: &SessionCx) -> SessionOrigin {
    let descriptor = adapter.descriptor();
    let text = |path: &Path| path.display().to_string();
    SessionOrigin {
        machine: sysinfo::System::host_name().unwrap_or_default(),
        os: std::env::consts::OS.to_owned(),
        user: std::env::var("USER").unwrap_or_default(),
        home: std::env::var("HOME").unwrap_or_default(),
        workspace_root: text(&cx.workspace_root),
        account_home: text(&cx.account_home.dir),
        meta_dir: text(&cx.meta_dir),
        harness: descriptor.name,
        harness_version: descriptor.tested_versions,
        harness_session_id: cx.harness_session_id.clone().unwrap_or_default(),
        session_key: cx.session_key.clone(),
        start_dir: cx
            .workspace_root
            .strip_prefix(cx.runtime.paths(&cx.workspace).inside)
            .map(text)
            .unwrap_or_default(),
    }
}

fn start_path(meta_dir: &Path, session_key: &str) -> PathBuf {
    meta_dir.join("starts").join(session_key)
}

/// Where a session's harness starts (section 7.2): fixed when the session is created, kept in
/// `<meta>/starts/<session key>` and in the bundle's origin, so that every later run of the
/// session, on this worker or another, starts where the first one did. A new session starts in
/// `single`, the workspace's one checkout, or in the workspace root when there is none; a
/// session that exists without a kept start began in the root and stays there.
pub fn session_start(
    cx: &mut SessionCx,
    existing: bool,
    single: Option<PathBuf>,
) -> Result<(), SyncError> {
    let kept = std::fs::read_to_string(start_path(&cx.meta_dir, &cx.session_key))
        .ok()
        .map(|text| safe_relative(text.trim()).unwrap_or_default());
    let start = match kept {
        Some(start) => start,
        None if existing => PathBuf::new(),
        None => single.unwrap_or_default(),
    };
    start_in(cx, &start)
}

/// Starts the session in `start` below the workspace root, or in the root when that directory
/// is not there, and keeps the choice.
fn start_in(cx: &mut SessionCx, start: &Path) -> Result<(), SyncError> {
    let paths = cx.runtime.paths(&cx.workspace);
    let start = if !start.as_os_str().is_empty() && paths.outside.join(start).is_dir() {
        start
    } else {
        Path::new("")
    };
    cx.workspace_root = if start.as_os_str().is_empty() {
        paths.inside
    } else {
        paths.inside.join(start)
    };
    let path = start_path(&cx.meta_dir, &cx.session_key);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(io("create the session start directory"))?;
    }
    std::fs::write(&path, start.display().to_string()).map_err(io("keep the session's start"))
}

/// Sync the session's bundle as the version after this worker's last one: upload the chunks
/// the platform lacks, then the manifest. Returns the version stored, or `None` when the
/// session has no files yet (the harness has not started it).
pub async fn sync_session(
    remote: &dyn SessionRemote,
    adapter: &dyn HarnessAdapter,
    cx: &SessionCx,
    target: &Target,
) -> Result<Option<u64>, SyncError> {
    if cx.harness_session_id.is_none() {
        return Ok(None);
    }
    let layout = adapter.session_layout(cx)?;
    if layout.files.is_empty() {
        return Ok(None);
    }
    let mut files = Vec::new();
    let mut contents = Vec::new();
    for file in &layout.files {
        let path = file_path(cx, file);
        let bytes = std::fs::read(&path).map_err(io(format!("read {}", file.rel.display())))?;
        let mode = file_mode(&path);
        let bytes = synced_bytes(file, bytes);
        files.push(SessionFile {
            path: file.rel.display().to_string(),
            size: bytes.len() as u64,
            mode,
            chunks: chunk_hashes(&bytes)
                .iter()
                .map(|h| h.as_bytes().to_vec())
                .collect(),
            root: root_of(file.root).into(),
            line_delimited: file.line_delimited,
            append_only: file.append_only,
        });
        contents.push(bytes);
    }
    let mut local = load_state(&cx.meta_dir, &target.session_id).unwrap_or_default();
    let manifest = SessionManifest {
        run_id: target.run_id.clone(),
        attempt: target.attempt,
        session_id: target.session_id.clone(),
        version: local.version + 1,
        files,
        origin: Some(origin(adapter, cx)),
    };
    for content in &contents {
        upload_chunks(remote, content).await?;
    }
    for _ in 0..MISSING_ROUNDS {
        match remote.put_manifest(&manifest).await? {
            CopyAnswer::Accepted(version) => {
                local.version = version;
                local.harness_session_id = manifest
                    .origin
                    .as_ref()
                    .map(|o| o.harness_session_id.clone())
                    .unwrap_or_default();
                save_state(&cx.meta_dir, &target.session_id, &local)?;
                return Ok(Some(version));
            }
            CopyAnswer::Missing(missing) => upload_listed(remote, &contents, &missing).await?,
            CopyAnswer::Stale => return Err(SyncError::Stale),
        }
    }
    Err(SyncError::Incomplete)
}

/// After a run's final sync succeeded, the local files are the acknowledged copy.
pub fn mark_synced(meta_dir: &Path, session_id: &str) -> Result<(), SyncError> {
    let mut state = load_state(meta_dir, session_id).unwrap_or_default();
    state.synced = true;
    save_state(meta_dir, session_id, &state)
}

fn file_path(cx: &SessionCx, file: &BundleFile) -> PathBuf {
    match file.root {
        BundleRoot::AccountHome => cx.account_home.dir.join(&file.rel),
        BundleRoot::Meta => cx.meta_dir.join(&file.rel),
    }
}

#[cfg(unix)]
fn file_mode(path: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::metadata(path).map_or(0o600, |m| m.permissions().mode() & 0o777)
}

#[cfg(not(unix))]
fn file_mode(_: &Path) -> u32 {
    0o600
}

/// A relative path that stays below its root.
pub(crate) fn safe_relative(path: &str) -> Option<PathBuf> {
    let path = PathBuf::from(path);
    let ok = !path.as_os_str().is_empty()
        && path.components().all(|c| matches!(c, Component::Normal(_)));
    ok.then_some(path)
}

/// Downloads chunks listed in order into `out`, verifying each against its hash, and the
/// total against `size`.
pub(crate) async fn download(
    remote: &dyn SessionRemote,
    chunks: &[Vec<u8>],
    size: u64,
    out: &mut Vec<u8>,
) -> Result<(), SyncError> {
    let expected = usize::try_from(size.div_ceil(CHUNK_BYTES as u64))
        .map_err(|_| SyncError::Corrupt("a size is too large".into()))?;
    if chunks.len() != expected {
        return Err(SyncError::Corrupt(
            "the chunk count does not match the size".into(),
        ));
    }
    for (index, raw) in chunks.iter().enumerate() {
        let hash = BlobHash::from_bytes(raw)
            .ok_or_else(|| SyncError::Corrupt("a chunk hash is not 32 bytes".into()))?;
        let bytes = match remote.get_chunk(hash, chunk_size(size, index)).await {
            Ok(Some(bytes)) => bytes,
            Ok(None) => return Err(SyncError::Incomplete),
            Err(ApiError::Malformed) => {
                return Err(SyncError::Corrupt(format!(
                    "chunk {hash} does not match its hash"
                )));
            }
            Err(error) => return Err(error.into()),
        };
        out.extend_from_slice(&bytes);
    }
    Ok(())
}

/// Refuses a manifest unless every file it lists belongs to the session store of `harness`,
/// before anything of it is downloaded or written (TMW-141).
fn check_shape(
    harness: &str,
    manifest: &v1::SessionManifest,
    session_id: &str,
) -> Result<(), SyncError> {
    let mut files = Vec::with_capacity(manifest.files.len());
    for file in &manifest.files {
        let root = match file.root() {
            v1::BundleRoot::AccountHome => SessionRoot::AccountHome,
            v1::BundleRoot::Meta => SessionRoot::Meta,
            v1::BundleRoot::Unspecified => {
                return Err(SyncError::Refused(format!("{:?} names no root", file.path)));
            }
        };
        files.push((root, file.path.as_str()));
    }
    session_shape::check_manifest(harness, files, session_id).map_err(SyncError::Refused)
}

/// Restore the platform's current copy through the adapter's import, into `cx`. Returns the
/// version restored and what the import did, or `None` when the platform has no copy this
/// worker may read.
pub async fn restore_session(
    remote: &dyn SessionRemote,
    adapter: &dyn HarnessAdapter,
    cx: &mut SessionCx,
    target: &Target,
    scratch: &Path,
) -> Result<Option<(u64, ImportReport)>, SyncError> {
    let Some(manifest) = remote
        .get_manifest(&target.session_id, &target.run_id, target.attempt)
        .await?
    else {
        return Ok(None);
    };
    let origin = manifest.origin.clone().unwrap_or_default();
    check_shape(
        &adapter.descriptor().name,
        &manifest,
        &origin.harness_session_id,
    )?;
    start_in(cx, &safe_relative(&origin.start_dir).unwrap_or_default())?;
    let dir = scratch.join(format!(
        "restore-{}-{}",
        target.session_id, manifest.version
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let mut files = Vec::new();
    let bundle_dir = |root: BundleRoot| {
        dir.join("files").join(match root {
            BundleRoot::AccountHome => "account_home",
            BundleRoot::Meta => "meta",
        })
    };
    for file in &manifest.files {
        let rel = safe_relative(&file.path)
            .ok_or_else(|| SyncError::Corrupt(format!("unsafe path {:?}", file.path)))?;
        let root = match file.root() {
            v1::BundleRoot::Meta => BundleRoot::Meta,
            _ => BundleRoot::AccountHome,
        };
        let mut bytes = Vec::new();
        download(remote, &file.chunks, file.size, &mut bytes).await?;
        let target_path = bundle_dir(root).join(&rel);
        if let Some(parent) = target_path.parent() {
            std::fs::create_dir_all(parent).map_err(io("create the restore directory"))?;
        }
        std::fs::write(&target_path, &bytes).map_err(io("write a restored file"))?;
        files.push(BundleFile {
            root,
            rel,
            line_delimited: file.line_delimited,
            append_only: file.append_only,
        });
    }
    let bundle = Bundle {
        dir: dir.clone(),
        origin: Origin {
            machine: origin.machine,
            os: origin.os,
            user: origin.user,
            home: origin.home.into(),
            workspace_root: origin.workspace_root.into(),
            account_home: origin.account_home.into(),
            meta_dir: origin.meta_dir.into(),
            harness: origin.harness,
            harness_version: origin.harness_version,
            harness_session_id: origin.harness_session_id,
            session_key: origin.session_key,
        },
        files,
    };
    let report = adapter.import_session(cx, &bundle).await?;
    let _ = std::fs::remove_dir_all(&dir);
    save_state(
        &cx.meta_dir,
        &target.session_id,
        &LocalState {
            version: manifest.version,
            synced: true,
            harness_session_id: report.harness_session_id.clone(),
        },
    )?;
    Ok(Some((manifest.version, report)))
}

/// What happened to the session before the harness started (section 6.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Prepared {
    /// Resume from the files on this worker, or start a new session.
    Local,
    /// The platform's copy was restored, after moving any local files aside.
    Restored {
        version: u64,
        report: ImportReport,
        /// Local files the platform never acknowledged were kept aside and reported.
        diverged: bool,
    },
    /// The platform's copy could not be resumed here, so the harness starts a new session,
    /// which the caller seeds from the platform's record of the issue (section 6.7).
    Reseeded {
        /// Why the copy could not be resumed.
        reason: String,
    },
}

/// Decides which copy is current and makes it the one on this worker (section 6.3):
/// the platform's copy wins whenever it is newer than this worker's. With `reseed`, a copy
/// that can never be resumed here is given up for a new session, whose first sync is the
/// version after that copy; without it, and for any failure that may pass, the error is
/// returned.
pub async fn prepare_session(
    remote: &dyn SessionRemote,
    adapter: &dyn HarnessAdapter,
    cx: &mut SessionCx,
    target: &Target,
    platform_version: u64,
    scratch: &Path,
    reseed: bool,
) -> Result<Prepared, SyncError> {
    let local = load_state(&cx.meta_dir, &target.session_id);
    let mut local_cx = cx.clone();
    if let Some(state) = &local
        && !state.harness_session_id.is_empty()
    {
        local_cx.harness_session_id = Some(state.harness_session_id.clone());
    }
    let local_files = if local.is_some() && local_cx.harness_session_id.is_some() {
        adapter
            .session_layout(&local_cx)
            .map(|layout| layout.files)
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let present = !local_files.is_empty();
    let state = local.clone().unwrap_or_default();
    let prepared = if platform_version == 0 || (present && state.version >= platform_version) {
        if present {
            cx.harness_session_id = local_cx.harness_session_id.clone();
        }
        Prepared::Local
    } else {
        let mut diverged = false;
        if present {
            set_aside(&local_cx, &local_files, &target.session_id, state.version)?;
            if !state.synced {
                diverged = true;
                let report = SessionDivergence {
                    run_id: target.run_id.clone(),
                    attempt: target.attempt,
                    local_version: state.version,
                };
                if let Err(error) = remote.report_divergence(&target.session_id, &report).await {
                    tracing::warn!(%error, "could not report a divergent session copy");
                }
            }
        }
        let restored = restore_session(remote, adapter, cx, target, scratch)
            .await
            .and_then(|restored| restored.ok_or(SyncError::Incomplete));
        match restored {
            Ok((version, report)) => {
                cx.harness_session_id =
                    Some(report.harness_session_id.clone()).filter(|id| !id.is_empty());
                Prepared::Restored {
                    version,
                    report,
                    diverged,
                }
            }
            Err(error) if reseed && error.copy_cannot_resume() => {
                cx.harness_session_id = None;
                save_state(
                    &cx.meta_dir,
                    &target.session_id,
                    &LocalState {
                        version: platform_version,
                        synced: false,
                        harness_session_id: String::new(),
                    },
                )?;
                Prepared::Reseeded {
                    reason: error.to_string(),
                }
            }
            Err(error) => return Err(error),
        }
    };
    let mut state = load_state(&cx.meta_dir, &target.session_id).unwrap_or_default();
    state.synced = false;
    save_state(&cx.meta_dir, &target.session_id, &state)?;
    Ok(prepared)
}

/// Moves local session files to `<meta>/aside/<session>.<version>/`, where a person can ask
/// for them.
fn set_aside(
    cx: &SessionCx,
    files: &[BundleFile],
    session_id: &str,
    version: u64,
) -> Result<(), SyncError> {
    let stamp = time::OffsetDateTime::now_utc().unix_timestamp();
    let aside = cx
        .meta_dir
        .join("aside")
        .join(format!("{session_id}.{version}.{stamp}"));
    for file in files {
        let from = file_path(cx, file);
        if !from.exists() {
            continue;
        }
        let root = match file.root {
            BundleRoot::AccountHome => "account_home",
            BundleRoot::Meta => "meta",
        };
        let to = aside.join(root).join(&file.rel);
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent).map_err(io("create the aside directory"))?;
        }
        std::fs::rename(&from, &to).map_err(io("move a session file aside"))?;
    }
    Ok(())
}

/// Syncs a running session after its harness writes, at most once per two seconds.
pub(crate) struct LiveSync {
    wake: Arc<Notify>,
    stop: CancellationToken,
    task: tokio::task::JoinHandle<()>,
}

impl LiveSync {
    pub(crate) fn start(
        remote: Arc<dyn SessionRemote>,
        adapter: Arc<dyn HarnessAdapter>,
        cx: SessionCx,
        target: Target,
    ) -> Self {
        let wake = Arc::new(Notify::new());
        let stop = CancellationToken::new();
        let task = tokio::spawn({
            let wake = wake.clone();
            let stop = stop.clone();
            async move {
                loop {
                    tokio::select! {
                        () = stop.cancelled() => return,
                        () = wake.notified() => {}
                    }
                    tokio::select! {
                        () = stop.cancelled() => return,
                        () = tokio::time::sleep(DEBOUNCE) => {}
                    }
                    match sync_session(remote.as_ref(), adapter.as_ref(), &cx, &target).await {
                        Ok(_) => {}
                        Err(SyncError::Stale) => {
                            tracing::info!(session = %target.session_id, "the platform holds a newer copy; live sync stops");
                            return;
                        }
                        Err(error) => tracing::warn!(%error, "a live session sync failed"),
                    }
                }
            }
        });
        Self { wake, stop, task }
    }

    /// The harness completed something: sync soon.
    pub(crate) fn touch(&self) {
        self.wake.notify_one();
    }

    /// Stop syncing and wait for a sync in progress.
    pub(crate) async fn stop(self) {
        self.stop.cancel();
        let _ = self.task.await;
    }
}

#[cfg(test)]
mod busy_tests {
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;

    fn busy_answer() -> ApiError {
        ApiError::Status {
            status: 429,
            message: "busy".into(),
        }
    }

    #[tokio::test]
    async fn a_busy_upload_is_tried_again_until_it_is_taken() {
        let tries = AtomicU32::new(0);
        let result = while_busy(Duration::from_secs(60), || async {
            if tries.fetch_add(1, Ordering::SeqCst) < 3 {
                Err(busy_answer())
            } else {
                Ok("taken")
            }
        })
        .await;
        assert_eq!(result.unwrap(), "taken");
        assert_eq!(tries.load(Ordering::SeqCst), 4);
    }

    #[tokio::test]
    async fn a_busy_upload_gives_up_at_its_deadline_and_any_other_answer_ends_it() {
        let started = tokio::time::Instant::now();
        let result: Result<(), _> =
            while_busy(Duration::from_secs(1), || async { Err(busy_answer()) }).await;
        assert!(matches!(result, Err(ApiError::Status { status: 429, .. })));
        assert!(started.elapsed() < Duration::from_secs(3));

        let tries = AtomicU32::new(0);
        let result: Result<(), _> = while_busy(Duration::from_secs(60), || async {
            tries.fetch_add(1, Ordering::SeqCst);
            Err(ApiError::Status {
                status: 412,
                message: "this worker does not hold the run's current attempt".into(),
            })
        })
        .await;
        assert!(matches!(result, Err(ApiError::Status { status: 412, .. })));
        assert_eq!(tries.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn the_busy_uploads_of_one_run_end_share_its_deadline() {
        let started = tokio::time::Instant::now();
        RUN_END_BUSY_UNTIL
            .scope(started + Duration::from_secs(1), async {
                for _ in 0..3 {
                    let result: Result<(), _> =
                        while_busy(Duration::from_secs(60), || async { Err(busy_answer()) }).await;
                    assert!(matches!(result, Err(ApiError::Status { status: 429, .. })));
                }
            })
            .await;
        assert!(started.elapsed() < Duration::from_secs(3));
    }
}
