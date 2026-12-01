//! Drives in a run's workspace (architecture section 8.8 and Appendix A, DRV-1): the manifest an
//! assignment carries, and the write-back of what the run changed under `drive/` when it ends.
//! The write-back writes as the run's team, through the same path check, scopes, quota, and
//! versions as `drive.write`; it never fails as a whole for one file, and says what it did with
//! each in the run's transcript.

use std::collections::BTreeMap;

use gremlet_core::blob::{
    BlobHash, DRIVE_SYNC_MAX_BYTES, DRIVE_SYNC_MAX_FILES, MAX_WORKER_BLOB_BYTES,
};
use gremlet_core::drive_path::portable;
use gremlet_core::id::{DriveId, RunId};
use gremlet_core::worker::WorkerCredential;
use gremlet_core::{Error, ErrorCode, Result};
use gremlet_db::Sight;
use gremlet_db::{DriveDeleter, DriveReader, NewDriveVersion, NewEvent, Tenant};
use serde::Serialize;
use serde_json::json;
use time::OffsetDateTime;
use uuid::Uuid;

use super::drive::{
    DriveFile, DriveScope, FILE_MAX_BYTES, Target, add_version, check_path, hash_of, room_for,
    team_refusal,
};
use crate::blobs::{BlobServiceError, UPLOAD_LOCK_WAIT};
use crate::operation::{Change, ChangeKind};
use crate::platform::{Platform, ended, internal};
use crate::runs::{DriveEntry, DriveSnapshot};
use crate::toolset::within_limits;

/// The most changes one write-back carries.
const MAX_CHANGES: usize = 10_000;

/// What one prepare or write-back may still carry: once a file would take it past its bytes or
/// its files, that file and every later one are left out.
struct Allowance {
    bytes: u64,
    files: usize,
    full: bool,
}

impl Allowance {
    fn new(bytes: u64, files: usize) -> Self {
        Self {
            bytes,
            files,
            full: false,
        }
    }

    /// Whether a file of `size` bytes still fits, counting it when it does.
    fn take(&mut self, size: u64) -> bool {
        self.full = self.full || self.files == 0 || size > self.bytes;
        if !self.full {
            self.bytes -= size;
            self.files -= 1;
        }
        !self.full
    }
}

/// The Drives an assignment carries, each with the current version of its files outside the
/// reserved folders: the organization's, read-only, and the project's and the team's, writable.
/// No member's Drive goes to any worker. A Drive nothing was written to yet comes with no id and
/// no files. The files are capped as [`cap`] says.
pub(crate) async fn run_drives(
    tenant: &mut Tenant,
    team_id: Uuid,
    project_id: Uuid,
    responsible_member_id: Uuid,
) -> Result<Vec<DriveSnapshot>> {
    let reader = DriveReader {
        member_id: responsible_member_id,
        see_private: false,
        team_id: Some(team_id),
    };
    let targets = [
        (DriveScope::Organization, None, false),
        (DriveScope::Project, Some(project_id), true),
        (DriveScope::Team, Some(team_id), true),
    ];
    let mut drives = Vec::with_capacity(targets.len());
    for (scope, owner, writable) in targets {
        let target = Target { scope, owner };
        let mut snapshot = DriveSnapshot {
            scope: scope.as_str().to_owned(),
            drive_id: String::new(),
            writable,
            files: Vec::new(),
            left_out: 0,
        };
        if let Some(drive) = tenant.find_drive(target.stored()).await.map_err(internal)? {
            snapshot.drive_id = DriveId::from_uuid(drive.id).to_string();
            for row in tenant
                .list_drive_files(drive.id, reader, None, false, i64::MAX)
                .await
                .map_err(internal)?
            {
                if check_path(&row.path).is_err() {
                    continue;
                }
                snapshot.files.push(DriveEntry {
                    sha256: hash_of(&row)?.to_string(),
                    version: u32::try_from(row.current_version).map_err(internal)?,
                    size: u64::try_from(row.size).map_err(internal)?,
                    other_team: row.content_team_id.is_some_and(|team| team != team_id),
                    path: row.path,
                });
            }
        }
        drives.push(snapshot);
    }
    cap(&mut drives, DRIVE_SYNC_MAX_BYTES, DRIVE_SYNC_MAX_FILES);
    Ok(drives)
}

/// Keeps what one prepare copies within `max_bytes` and `max_files`, counting each Drive's
/// left-out files. The team's Drive comes first, then the project's and the organization's,
/// each by path. A file above the worker's blob limit, or named so that some operating system
/// cannot hold it, is always left out and counts toward neither limit, and once a file would pass
/// either limit, every later one is left out.
fn cap(drives: &mut [DriveSnapshot], max_bytes: u64, max_files: usize) {
    const ORDER: [&str; 3] = ["team", "project", "organization"];
    let mut order: Vec<usize> = (0..drives.len()).collect();
    order.sort_by_key(|&at| ORDER.iter().position(|scope| *scope == drives[at].scope));
    let mut allowance = Allowance::new(max_bytes, max_files);
    for at in order {
        let drive = &mut drives[at];
        for file in std::mem::take(&mut drive.files) {
            if file.size > MAX_WORKER_BLOB_BYTES as u64
                || !portable(&file.path)
                || !allowance.take(file.size)
            {
                drive.left_out += 1;
                continue;
            }
            drive.files.push(file);
        }
    }
}

/// What a run changed under `drive/` in its workspace, as its worker reports it at the run's
/// end.
#[derive(Debug, Clone)]
pub struct ReportedDriveChanges {
    pub run_id: RunId,
    pub attempt: u32,
    pub changes: Vec<ReportedDriveChange>,
    /// Why the worker gave up reading `drive/`; nothing is then written back.
    pub abandoned: Option<String>,
}

/// One file the run wrote, changed, or deleted.
#[derive(Debug, Clone)]
pub struct ReportedDriveChange {
    /// "organization", "project", or "team"; any other scope is refused.
    pub scope: String,
    pub path: String,
    /// The version the workspace was prepared with; 0 for a file that was not there.
    pub base_version: u32,
    /// The content's hash; None for a deletion or a link.
    pub sha256: Option<BlobHash>,
    pub size: u64,
    pub deleted: bool,
    /// A link the worker found and did not follow, which is refused.
    pub link: bool,
}

/// What the write-back did with one reported change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DriveOutcome {
    pub scope: String,
    pub path: String,
    /// The version written. None when nothing was written.
    pub version: Option<i32>,
    /// A version newer than the one the run started from, which the written version replaced.
    /// Restore it to bring that content back.
    pub replaced_version: Option<i32>,
    /// The file was deleted.
    pub deleted: bool,
    /// Why the change was not applied.
    pub refused: Option<String>,
}

impl DriveOutcome {
    fn of(change: &ReportedDriveChange) -> Self {
        Self {
            scope: change.scope.clone(),
            path: change.path.clone(),
            version: None,
            replaced_version: None,
            deleted: false,
            refused: None,
        }
    }

    fn refused(change: &ReportedDriveChange, reason: impl Into<String>) -> Self {
        Self {
            refused: Some(reason.into()),
            ..Self::of(change)
        }
    }
}

/// The run, its team, and the author its versions carry, once the attempt is found to be the
/// run's current one and held by the worker.
struct Writer {
    run_id: Uuid,
    issue_id: Uuid,
    team_id: Uuid,
    project_id: Uuid,
    member_id: Uuid,
    agent: String,
}

/// A change applied: its outcome, and the file as the change feed shows it.
type Applied = (DriveOutcome, Option<Change>);

impl Platform {
    /// Takes content a run's write-back uses, from the worker that holds the run's current
    /// attempt, and records that this attempt uploaded it: the write-back takes content only by
    /// that record, so it never depends on what the content store held before. An attempt
    /// uploads no more than the write-back carries, [`DRIVE_SYNC_MAX_BYTES`] in
    /// [`DRIVE_SYNC_MAX_FILES`] different contents, and nothing once its write-back is recorded;
    /// when the attempt ends, the records no version uses are released.
    ///
    /// The fence and the limits are checked under the run's lock, which is released while the
    /// content is stored and taken again to record it, with both checked again. Content stored
    /// and then refused is handed to retention. Each lock is waited on for at most
    /// [`UPLOAD_LOCK_WAIT`]; past it the upload is refused as one to try again.
    pub async fn accept_drive_content(
        &self,
        worker: &WorkerCredential,
        run_id: RunId,
        attempt: u32,
        hash: BlobHash,
        bytes: bytes::Bytes,
    ) -> Result<()> {
        let attempt = i32::try_from(attempt)
            .ok()
            .filter(|a| *a > 0)
            .ok_or_else(|| Error::invalid_input("attempt"))?;
        let blobs = self
            .blobs()
            .ok_or_else(|| Error::internal("no content store is configured"))?;
        let org = worker.organization_id.uuid();
        let size = i64::try_from(bytes.len()).unwrap_or(i64::MAX);
        let mut tenant = self.tenant(org).await?;
        let admitted = admit_upload(&mut tenant, worker, run_id, attempt, hash, size).await;
        ended(tenant, admitted, internal).await?;
        blobs
            .upload(worker, hash, bytes)
            .await
            .map_err(|error| match error {
                BlobServiceError::HashMismatch | BlobServiceError::Size => {
                    Error::invalid_input(error.to_string())
                }
                BlobServiceError::Busy => Error::try_again(error.to_string()),
                error => internal(error),
            })?;
        let mut tenant = self.tenant(org).await?;
        let recorded = async {
            let run = admit_upload(&mut tenant, worker, run_id, attempt, hash, size).await?;
            tenant
                .record_drive_upload(run, attempt, hash)
                .await
                .map_err(internal)
        }
        .await;
        let recorded = ended(tenant, recorded, internal).await;
        if recorded.is_err() {
            let mut tenant = self.tenant(org).await?;
            let released = tenant.release_blob(hash).await.map_err(internal);
            ended(tenant, released, internal).await?;
        }
        recorded
    }

    /// Writes back what a run changed in the Drives of its workspace, as new versions by the
    /// run's team. Accepted only from the worker that holds the run's current attempt. Each
    /// change is applied or refused on its own: a write into a Drive the team may not change or
    /// into a reserved folder, a deletion of a file that changed since the run started, and a
    /// write past the quota are refused and noted. A write over a file that changed since the
    /// run started still becomes the current version and names the version it replaced. The
    /// outcomes are returned and recorded as the run's `drive.synced` event.
    pub async fn accept_drive_changes(
        &self,
        worker: &WorkerCredential,
        report: ReportedDriveChanges,
    ) -> Result<Vec<DriveOutcome>> {
        if report.changes.len() > MAX_CHANGES {
            return Err(Error::invalid_input("too many Drive changes in one report"));
        }
        let attempt = i32::try_from(report.attempt)
            .ok()
            .filter(|a| *a > 0)
            .ok_or_else(|| Error::invalid_input("attempt"))?;
        let mut tenant = self.tenant(worker.organization_id.uuid()).await?;
        let writer = writer(&mut tenant, worker, report.run_id, attempt).await?;
        if tenant
            .drive_synced(writer.issue_id, writer.run_id, attempt)
            .await
            .map_err(internal)?
        {
            return Err(Error::conflict(
                "this attempt's Drive changes were already written back",
            ));
        }
        if let Some(reason) = &report.abandoned {
            append_synced(&mut tenant, &writer, attempt, &[], Some(reason)).await?;
            tenant.commit().await.map_err(internal)?;
            return Ok(Vec::new());
        }
        let quota = self.drive_quota();
        let mut allowance = Allowance::new(DRIVE_SYNC_MAX_BYTES, DRIVE_SYNC_MAX_FILES);
        let mut paths = BTreeMap::new();
        let mut outcomes = Vec::with_capacity(report.changes.len());
        let mut changes = Vec::new();
        for (at, change) in report.changes.iter().enumerate() {
            let written = !change.deleted && !change.link;
            if written && !allowance.take(change.size) {
                outcomes.push(DriveOutcome::refused(
                    change,
                    format!(
                        "over_limit: one write-back carries at most {} MiB in {} files, as a \
                         workspace is prepared with, so {} was not written back; write it with \
                         drive_write",
                        DRIVE_SYNC_MAX_BYTES / 1024 / 1024,
                        DRIVE_SYNC_MAX_FILES,
                        change.path
                    ),
                ));
                continue;
            }
            if change.link {
                outcomes.push(DriveOutcome::refused(
                    change,
                    format!(
                        "link: {} is a link, which the worker neither follows nor reads",
                        change.path
                    ),
                ));
                continue;
            }
            let scope = match change.scope.as_str() {
                "organization" => DriveScope::Organization,
                "project" => DriveScope::Project,
                "team" => DriveScope::Team,
                other => {
                    outcomes.push(DriveOutcome::refused(
                        change,
                        format!("unknown_scope: {other} is not a Drive's scope"),
                    ));
                    continue;
                }
            };
            if let Some(reason) = team_refusal(scope) {
                outcomes.push(DriveOutcome::refused(change, reason));
                continue;
            }
            if let Err(error) = check_path(&change.path) {
                outcomes.push(DriveOutcome::refused(change, error.message));
                continue;
            }
            let target = Target {
                scope,
                owner: Some(if scope == DriveScope::Project {
                    writer.project_id
                } else {
                    writer.team_id
                }),
            };
            let operation = if change.deleted {
                "drive.delete"
            } else {
                "drive.write"
            };
            match within_limits(
                &mut tenant,
                writer.run_id,
                writer.team_id,
                operation,
                self.write_limits(),
            )
            .await
            {
                Err(error) if error.code == ErrorCode::RateLimited => {
                    outcomes.push(DriveOutcome::refused(change, error.message));
                    continue;
                }
                other => other?,
            }
            let applied = if change.deleted {
                delete(&mut tenant, &writer, target, change, &mut paths).await?
            } else {
                let text = self.reads_as_text(worker, change).await?;
                let context = Context {
                    writer: &writer,
                    attempt,
                    quota,
                };
                write(&mut tenant, &context, target, change, text, &mut paths).await?
            };
            let Some((outcome, feed)) = applied else {
                continue;
            };
            if feed.is_some() {
                tenant
                    .claim_tool_write(
                        writer.run_id,
                        &format!("drive-sync:{attempt}:{at}"),
                        writer.team_id,
                        operation,
                    )
                    .await
                    .map_err(internal)?;
            }
            outcomes.push(outcome);
            changes.extend(feed);
        }
        append_synced(&mut tenant, &writer, attempt, &outcomes, None).await?;
        crate::orchestration::publish(&mut tenant, &changes).await?;
        tenant.commit().await.map_err(internal)?;
        self.notify_changes();
        Ok(outcomes)
    }

    /// Whether a written file's content is UTF-8 text, for the media type of a new file, read
    /// from the content store before the write-back's transaction. None when it cannot tell.
    async fn reads_as_text(
        &self,
        worker: &WorkerCredential,
        change: &ReportedDriveChange,
    ) -> Result<Option<bool>> {
        let Some(hash) = change.sha256.filter(|_| !change.deleted) else {
            return Ok(None);
        };
        if change.size == 0 || change.size > FILE_MAX_BYTES as u64 {
            return Ok(None);
        }
        let Some(blobs) = self.blobs() else {
            return Ok(None);
        };
        let bytes = blobs
            .get(worker.organization_id, hash)
            .await
            .map_err(internal)?;
        Ok(bytes.map(|bytes| std::str::from_utf8(&bytes).is_ok()))
    }
}

/// Whether the run's current attempt, held by `worker`, may record an upload of `hash` of `size`
/// bytes, under the run's lock: the fence, no write-back yet, and the write-back's limits.
/// Returns the run.
async fn admit_upload(
    tenant: &mut Tenant,
    worker: &WorkerCredential,
    run_id: RunId,
    attempt: i32,
    hash: BlobHash,
    size: i64,
) -> Result<Uuid> {
    tenant
        .set_lock_timeout(UPLOAD_LOCK_WAIT)
        .await
        .map_err(internal)?;
    let writer = writer(tenant, worker, run_id, attempt).await?;
    if tenant
        .drive_synced(writer.issue_id, writer.run_id, attempt)
        .await
        .map_err(internal)?
    {
        return Err(Error::conflict(
            "drive_synced: the attempt's write-back is recorded, so it takes no more uploads",
        ));
    }
    let again = tenant
        .drive_uploaded(writer.run_id, attempt, hash)
        .await
        .map_err(internal)?;
    let (files, stored) = tenant
        .drive_uploads(writer.run_id, attempt)
        .await
        .map_err(internal)?;
    if !again
        && (files >= DRIVE_SYNC_MAX_FILES as i64
            || stored.saturating_add(size) > DRIVE_SYNC_MAX_BYTES as i64)
    {
        return Err(Error::conflict(format!(
            "over_limit: one attempt uploads at most {} MiB in {} files for its write-back, \
             as the write-back carries",
            DRIVE_SYNC_MAX_BYTES / 1024 / 1024,
            DRIVE_SYNC_MAX_FILES
        )));
    }
    Ok(writer.run_id)
}

/// Fences the report: the attempt must be the run's current one, held by this worker.
async fn writer(
    tenant: &mut Tenant,
    worker: &WorkerCredential,
    run_id: RunId,
    attempt: i32,
) -> Result<Writer> {
    let run = tenant
        .lock_run(run_id.uuid())
        .await
        .map_err(|error| {
            if gremlet_db::lock_not_available(&error) {
                Error::try_again("busy: the run is taking another upload; try again")
            } else {
                internal(error)
            }
        })?
        .ok_or_else(|| Error::not_found("no run has this id"))?;
    let holder = tenant
        .run_holder(run.id)
        .await
        .map_err(internal)?
        .ok_or_else(|| Error::not_found("no run has this id"))?;
    let ended = tenant
        .current_attempt(run.id)
        .await
        .map_err(internal)?
        .is_none_or(|row| row.attempt != attempt || row.ended_at.is_some() || row.finished());
    if ended || !holder.held_by(worker.worker_id.uuid(), attempt) {
        return Err(Error::conflict(
            "this worker does not hold the run's current attempt",
        ));
    }
    let team = tenant
        .get_team(run.team_id, &Sight::all())
        .await
        .map_err(internal)?
        .ok_or_else(|| internal("a run's team is gone"))?;
    let agent = tenant
        .list_agents(&[team.id], true)
        .await
        .map_err(internal)?
        .into_iter()
        .find(|agent| agent.kind == "lead")
        .ok_or_else(|| Error::conflict("the team has no lead"))?
        .handle;
    Ok(Writer {
        run_id: run.id,
        issue_id: run.issue_id,
        team_id: team.id,
        project_id: team.project_id,
        member_id: run.responsible_member_id,
        agent,
    })
}

/// The change-feed entry for a file the write-back changed.
async fn changed(
    tenant: &mut Tenant,
    writer: &Writer,
    target: Target,
    drive: Uuid,
    path: &str,
    kind: ChangeKind,
) -> Result<(DriveFile, Change)> {
    let reader = DriveReader {
        member_id: writer.member_id,
        see_private: false,
        team_id: Some(writer.team_id),
    };
    let row = tenant
        .get_drive_file(drive, path, None, reader)
        .await
        .map_err(internal)?
        .ok_or_else(|| internal("a Drive file vanished while it was written"))?;
    let file = DriveFile::read_by(Some(writer.team_id), target, &row);
    let change = file.change(tenant, target, kind).await?;
    Ok((file, change))
}

/// Deletes a file the run deleted, unless it changed since the run started. A file that is
/// already gone needs nothing.
async fn delete(
    tenant: &mut Tenant,
    writer: &Writer,
    target: Target,
    change: &ReportedDriveChange,
    paths: &mut BTreeMap<Uuid, Option<Vec<String>>>,
) -> Result<Option<Applied>> {
    let path = change.path.as_str();
    let Some(drive) = tenant.find_drive(target.stored()).await.map_err(internal)? else {
        return Ok(None);
    };
    let Some(row) = tenant
        .lock_drive_file(drive.id, path)
        .await
        .map_err(internal)?
        .filter(|row| row.deleted_at.is_none())
    else {
        return Ok(None);
    };
    if u32::try_from(row.current_version).ok() != Some(change.base_version) {
        let reason = format!(
            "changed_since_prepare: {path} is at version {} and the run started from version \
             {}, so the run's deletion was not applied",
            row.current_version, change.base_version
        );
        return Ok(Some((DriveOutcome::refused(change, reason), None)));
    }
    let by = DriveDeleter {
        member_id: writer.member_id,
        team_id: Some(writer.team_id),
        agent: Some(&writer.agent),
        run_id: Some(writer.run_id),
    };
    tenant
        .delete_drive_file(row.id, by)
        .await
        .map_err(internal)?;
    if let Some(Some(paths)) = paths.get_mut(&drive.id) {
        paths.retain(|kept| kept != path);
    }
    let (_, feed) = changed(tenant, writer, target, drive.id, path, ChangeKind::Deleted).await?;
    let outcome = DriveOutcome {
        deleted: true,
        ..DriveOutcome::of(change)
    };
    Ok(Some((outcome, Some(feed))))
}

/// Who writes a write-back's versions, and within what.
struct Context<'a> {
    writer: &'a Writer,
    attempt: i32,
    quota: Option<i64>,
}

/// Writes a file the run wrote as its next version. Content the file already has needs
/// nothing. `paths` keeps each Drive's paths for the clash check once they were read.
async fn write(
    tenant: &mut Tenant,
    cx: &Context<'_>,
    target: Target,
    change: &ReportedDriveChange,
    text: Option<bool>,
    paths: &mut BTreeMap<Uuid, Option<Vec<String>>>,
) -> Result<Option<Applied>> {
    let writer = cx.writer;
    let path = change.path.as_str();
    let refused = |reason: String| Ok(Some((DriveOutcome::refused(change, reason), None)));
    let Some(hash) = change.sha256 else {
        return refused(format!(
            "content_missing: {path} was reported without its content's hash"
        ));
    };
    let size = i64::try_from(change.size).unwrap_or(i64::MAX);
    if size < 1 || size > FILE_MAX_BYTES as i64 {
        return refused(format!(
            "file_size: {path} has {size} bytes, and a Drive file has 1 byte to 10 MiB"
        ));
    }
    let indexed = tenant
        .blob(hash)
        .await
        .map_err(internal)?
        .is_some_and(|blob| blob.size == size);
    let granted = indexed
        && tenant
            .drive_uploaded(writer.run_id, cx.attempt, hash)
            .await
            .map_err(internal)?;
    if !granted {
        return refused(format!(
            "content_missing: the content of {path} was not uploaded for this attempt"
        ));
    }
    let drive = tenant
        .ensure_drive(Uuid::now_v7(), target.stored())
        .await
        .map_err(internal)?;
    let existing = tenant
        .lock_drive_file(drive.id, path)
        .await
        .map_err(internal)?;
    let live = existing.as_ref().filter(|row| row.deleted_at.is_none());
    if let Some(row) = live
        && hash_of(row)? == hash
    {
        return Ok(None);
    }
    let current_version = live.map_or(0, |row| row.current_version);
    if let Err(error) = room_for(tenant, (cx.quota, false), drive.id, size, hash).await {
        if error.code == ErrorCode::Conflict {
            return refused(error.message);
        }
        return Err(error);
    }
    let source = tenant
        .other_team_content(writer.project_id, writer.team_id, hash)
        .await
        .map_err(internal)?;
    let replaced_version = (current_version > 0
        && u32::try_from(current_version).ok() != Some(change.base_version))
    .then_some(current_version);
    let media_type = match (&existing, text) {
        (Some(row), _) => row.media_type.clone(),
        (None, Some(true)) if path.ends_with(".md") => "text/markdown".to_owned(),
        (None, Some(true)) => "text/plain".to_owned(),
        (None, _) => "application/octet-stream".to_owned(),
    };
    let version = NewDriveVersion {
        id: Uuid::now_v7(),
        blob_hash: hash,
        size,
        media_type: &media_type,
        written_by_member_id: writer.member_id,
        written_by_team_id: Some(writer.team_id),
        written_by_agent: Some(&writer.agent),
        written_by_run_id: Some(writer.run_id),
        content_team_id: Some(source.unwrap_or(writer.team_id)),
        restored_from_version: None,
        replaced_version,
        started_from_version: Some(i32::try_from(change.base_version).unwrap_or(i32::MAX)),
    };
    let known = paths.entry(drive.id).or_default();
    let kind = match add_version(tenant, drive.id, path, existing, &version, known).await {
        Ok(kind) => kind,
        Err(error) if error.code == ErrorCode::InvalidInput => return refused(error.message),
        Err(error) => return Err(error),
    };
    let (file, feed) = changed(tenant, writer, target, drive.id, path, kind).await?;
    let outcome = DriveOutcome {
        version: Some(file.version),
        replaced_version,
        ..DriveOutcome::of(change)
    };
    Ok(Some((outcome, Some(feed))))
}

/// The run's `drive.synced` event: each version written with the newer version it replaced, if
/// any, each file deleted, and each change refused with its reason; or why the worker abandoned
/// the write-back.
async fn append_synced(
    tenant: &mut Tenant,
    writer: &Writer,
    attempt: i32,
    outcomes: &[DriveOutcome],
    abandoned: Option<&str>,
) -> Result<()> {
    let written: Vec<_> = outcomes
        .iter()
        .filter_map(|o| {
            o.version.map(|version| {
                json!({ "scope": o.scope, "path": o.path, "version": version,
                    "replaced_version": o.replaced_version })
            })
        })
        .collect();
    let deleted: Vec<_> = outcomes
        .iter()
        .filter(|o| o.deleted)
        .map(|o| json!({ "scope": o.scope, "path": o.path }))
        .collect();
    let refused: Vec<_> = outcomes
        .iter()
        .filter_map(|o| {
            let reason = o.refused.as_ref()?;
            Some(json!({ "scope": o.scope, "path": o.path, "reason": reason }))
        })
        .collect();
    let mut text = format!(
        "The run's Drive changes were written back: {} file(s) written and {} deleted.",
        written.len(),
        deleted.len()
    );
    for o in outcomes {
        if let (Some(version), Some(replaced)) = (o.version, o.replaced_version) {
            text.push_str(&format!(
                " {}/{} changed since the run started: version {version} replaced version \
                 {replaced}, which can be restored.",
                o.scope, o.path
            ));
        }
    }
    if !refused.is_empty() {
        text.push_str(&format!(" {} change(s) were refused.", refused.len()));
    }
    if let Some(reason) = abandoned {
        text = format!("The run's Drive changes were not written back: {reason}.");
    }
    let event = NewEvent {
        attempt: None,
        session_agent_id: None,
        kind: "drive.synced".to_owned(),
        item_id: String::new(),
        payload: json!({
            "attempt": attempt,
            "text": text,
            "written": written,
            "deleted": deleted,
            "refused": refused,
            "abandoned": abandoned,
        }),
        occurred_at: OffsetDateTime::now_utc(),
        backfilled: false,
    };
    tenant
        .append_events(writer.issue_id, writer.run_id, &[event])
        .await
        .map_err(internal)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drive(scope: &str, sizes: &[u64]) -> DriveSnapshot {
        DriveSnapshot {
            scope: scope.to_owned(),
            drive_id: String::new(),
            writable: false,
            files: sizes
                .iter()
                .enumerate()
                .map(|(at, size)| DriveEntry {
                    path: format!("{at:03}.txt"),
                    version: 1,
                    sha256: String::new(),
                    size: *size,
                    other_team: false,
                })
                .collect(),
            left_out: 0,
        }
    }

    fn kept(drives: &[DriveSnapshot]) -> Vec<(&str, Vec<&str>, u32)> {
        drives
            .iter()
            .map(|d| {
                let paths = d.files.iter().map(|f| f.path.as_str()).collect();
                (d.scope.as_str(), paths, d.left_out)
            })
            .collect()
    }

    #[test]
    fn the_team_s_drive_comes_first_and_a_file_past_the_byte_limit_ends_the_copy() {
        let huge = MAX_WORKER_BLOB_BYTES as u64 + 1;
        let mut drives = [
            drive("organization", &[10]),
            drive("project", &[30, 50, 1]),
            drive("team", &[huge, 40]),
        ];
        cap(&mut drives, 100, 100);
        assert_eq!(
            kept(&drives),
            [
                ("organization", vec![], 1),
                ("project", vec!["000.txt"], 2),
                ("team", vec!["001.txt"], 1),
            ],
            "the oversized file counts toward nothing, and nothing follows the first that does not fit"
        );
    }

    #[test]
    fn a_file_some_disk_cannot_hold_is_left_out_and_counts_toward_nothing() {
        let mut drives = [drive("project", &[1, 1, 1])];
        drives[0].files[0].path = "nul.txt".to_owned();
        drives[0].files[1].path = "notes/a:b.md".to_owned();
        cap(&mut drives, DRIVE_SYNC_MAX_BYTES, 1);
        assert_eq!(kept(&drives), [("project", vec!["002.txt"], 2)]);
    }

    #[test]
    fn a_file_past_the_count_limit_ends_the_copy() {
        let mut drives = [drive("organization", &[1, 1]), drive("team", &[1, 1, 1])];
        cap(&mut drives, DRIVE_SYNC_MAX_BYTES, 4);
        assert_eq!(
            kept(&drives),
            [
                ("organization", vec!["000.txt"], 1),
                ("team", vec!["000.txt", "001.txt", "002.txt"], 0),
            ]
        );
    }
}
