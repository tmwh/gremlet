//! Drives (architecture section 8.8, DRV-1): one Drive per organization, project, team, and
//! member, holding versioned files outside git. People read the Drives they can see and
//! restore versions; a team reads the four Drives of its run, and its lead writes its own
//! team's Drive and its project's. The read rule is the SQL function `drive_readable`, the same
//! for both.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use gremlet_core::blob::BlobHash;
use gremlet_core::id::{
    DriveFileId, DriveFileVersionId, DriveId, MemberId, ProjectId, RunId, TeamId,
};
use gremlet_core::model::Role;
use gremlet_core::timestamp::Timestamp;
use gremlet_core::{Error, Result};
use gremlet_db::{DriveDeleter, DriveFileRow, DriveReader, DriveRow, NewDriveVersion};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::attachment::storable_media_type;
use super::structure::sees_private;
use crate::operation::{
    Capability, Change, ChangeKind, Cx, Decision, Effect, Exposure, HttpBinding, Operation,
    OperationDef,
};
use crate::platform::internal;

/// The largest file a Drive holds.
const FILE_MAX_BYTES: usize = 10 * 1024 * 1024;

/// The largest file a team reads through drive_read.
const TEAM_READ_MAX_BYTES: i64 = 1024 * 1024;

/// The most files one listing returns.
const LIST_MAX: i64 = 1000;

const MIB: i64 = 1024 * 1024;

/// Restoring a version is a person's operation (PRD: Drive history and restore).
const PEOPLE: Exposure = Exposure {
    api: true,
    mcp_remote: true,
    mcp_injected: false,
    cli: true,
};

/// Whose Drive a call reaches.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum DriveScope {
    /// The organization's Drive: every member reads it, and owners and admins change it.
    Organization,
    /// A project's Drive, as visible as the project.
    Project,
    /// A team's Drive, as visible as the team.
    Team,
    /// A member's own Drive. No other person reads it, owners and admins included; a team the
    /// member is responsible for reads it during its runs, and everyone who sees the issue
    /// reads that run's transcript.
    Member,
}

impl DriveScope {
    fn as_str(self) -> &'static str {
        match self {
            Self::Organization => "organization",
            Self::Project => "project",
            Self::Team => "team",
            Self::Member => "member",
        }
    }
}

/// A Drive as the caller named it, resolved to its owner.
#[derive(Clone, Copy, Debug)]
struct Target {
    scope: DriveScope,
    owner: Option<Uuid>,
}

impl Target {
    fn stored(self) -> gremlet_db::DriveScope<'static> {
        let pick = |scope| (self.scope == scope).then_some(self.owner).flatten();
        gremlet_db::DriveScope {
            scope_type: self.scope.as_str(),
            project_id: pick(DriveScope::Project),
            team_id: pick(DriveScope::Team),
            member_id: pick(DriveScope::Member),
        }
    }

    fn scope_id(self) -> Option<String> {
        let owner = self.owner?;
        Some(match self.scope {
            DriveScope::Organization => return None,
            DriveScope::Project => ProjectId::from_uuid(owner).to_string(),
            DriveScope::Team => TeamId::from_uuid(owner).to_string(),
            DriveScope::Member => MemberId::from_uuid(owner).to_string(),
        })
    }

    fn reference(self, drive: Option<Uuid>) -> DriveRef {
        DriveRef {
            id: drive.map(DriveId::from_uuid),
            scope: self.scope,
            scope_id: self.scope_id(),
        }
    }
}

fn bad_id(scope: DriveScope) -> Error {
    Error::invalid_input(format!("scope_id is not a {} id", scope.as_str()))
}

/// Resolves the Drive a call names. A team reaches only the four Drives of its run; a person
/// reaches the organization's, a project's or a team's they can see, and their own.
async fn resolve(cx: &mut Cx, scope: DriveScope, scope_id: Option<&str>) -> Result<Target> {
    if scope == DriveScope::Organization {
        if scope_id.is_some() {
            return Err(Error::invalid_input(
                "the organization's Drive takes no scope_id",
            ));
        }
        return Ok(Target { scope, owner: None });
    }
    let given = match (scope, scope_id) {
        (_, None) => None,
        (DriveScope::Project, Some(text)) => {
            Some(text.parse::<ProjectId>().map_err(|_| bad_id(scope))?.uuid())
        }
        (DriveScope::Team, Some(text)) => {
            Some(text.parse::<TeamId>().map_err(|_| bad_id(scope))?.uuid())
        }
        (_, Some(text)) => Some(text.parse::<MemberId>().map_err(|_| bad_id(scope))?.uuid()),
    };
    if let Some(caller) = cx.principal().team().cloned() {
        let own = match scope {
            DriveScope::Project => {
                cx.tenant()
                    .get_team(caller.team_id.uuid(), true)
                    .await
                    .map_err(internal)?
                    .ok_or_else(|| Error::forbidden("this team does not exist"))?
                    .project_id
            }
            DriveScope::Team => caller.team_id.uuid(),
            _ => caller.member_id.uuid(),
        };
        if given.is_some_and(|given| given != own) {
            return Err(Error::forbidden(
                "a team reaches only the Drives of its run: the organization's, its project's, \
                 its own, and its responsible member's; leave scope_id out to name them",
            ));
        }
        return Ok(Target {
            scope,
            owner: Some(own),
        });
    }
    let see_private = sees_private(cx);
    let owner = match scope {
        DriveScope::Project => {
            let id = given.ok_or_else(|| Error::invalid_input("name the project with scope_id"))?;
            cx.tenant()
                .get_project(id, see_private)
                .await
                .map_err(internal)?
                .ok_or_else(|| Error::not_found("no project has this id"))?;
            id
        }
        DriveScope::Team => {
            let id = given.ok_or_else(|| Error::invalid_input("name the team with scope_id"))?;
            cx.tenant()
                .get_team(id, see_private)
                .await
                .map_err(internal)?
                .ok_or_else(|| Error::not_found("no team has this id"))?;
            id
        }
        _ => {
            let own = cx.principal().member_id().uuid();
            if given.is_some_and(|given| given != own) {
                return Err(Error::forbidden(
                    "a member's Drive is read and changed by that member alone, owners and \
                     admins included",
                ));
            }
            own
        }
    };
    Ok(Target {
        scope,
        owner: Some(owner),
    })
}

/// Who may change a Drive, once it resolved. A team's lead writes its own Drive and its
/// project's; a person writes the organization's Drive as an owner or admin, a project's or a
/// team's they can see, and their own.
fn may_write(cx: &Cx, target: Target) -> Decision {
    let refused = |reason: &str| Decision::Deny(format!("drive_read_only: {reason}"));
    if cx.principal().team().is_some() {
        return match target.scope {
            DriveScope::Project | DriveScope::Team => Decision::Allow,
            DriveScope::Organization => refused(
                "a team writes its own Drive and its project's; ask a person to change the \
                 organization's Drive",
            ),
            DriveScope::Member => refused(
                "a team writes its own Drive and its project's; the member's Drive is theirs to \
                 change, so put what they should see in a comment or your team's Drive",
            ),
        };
    }
    let manager = matches!(cx.principal().role(), Role::Owner | Role::Admin);
    if target.scope == DriveScope::Organization && !manager {
        return refused("only owners and admins change the organization's Drive");
    }
    Decision::Allow
}

fn reader(cx: &Cx) -> DriveReader {
    DriveReader {
        member_id: cx.principal().member_id().uuid(),
        see_private: sees_private(cx),
        team_id: cx.principal().team().map(|caller| caller.team_id.uuid()),
    }
}

/// Checks a path: relative, separated by `/`, without empty, `.` or `..` segments, outside the
/// reserved folders.
fn check_path(path: &str) -> Result<&str> {
    let invalid = |reason: &str| Err(Error::invalid_input(format!("path {reason}")));
    let length = path.chars().count();
    if !(1..=1024).contains(&length) {
        return invalid("must have 1 to 1024 characters");
    }
    if path.contains('\\') || path.chars().any(char::is_control) {
        return invalid("must not contain a backslash or a control character");
    }
    let segments: Vec<&str> = path.split('/').collect();
    if segments.len() > 32 {
        return invalid("must have at most 32 segments");
    }
    for segment in &segments {
        if segment.is_empty() || *segment == "." || *segment == ".." {
            return invalid(
                "must be relative, with segments separated by single slashes and no . or .. \
                 segment",
            );
        }
        if segment.chars().count() > 255 {
            return invalid("must have segments of at most 255 characters");
        }
    }
    let reserved = match segments[0] {
        "rules" => Some("rules are changed with rule_upsert"),
        "memory" => Some("team memory is written with memory_write"),
        "skills" => Some("skills are not written through a Drive yet"),
        _ => None,
    };
    if let Some(instead) = reserved {
        return Err(Error::invalid_input(format!(
            "reserved_path: {}/ is reserved for context items; {instead}",
            segments[0]
        )));
    }
    Ok(path)
}

/// Bytes as MiB with one decimal, rounded up.
fn mib(bytes: i64) -> String {
    let tenths = (bytes * 10 + MIB - 1) / MIB;
    format!("{}.{}", tenths / 10, tenths % 10)
}

/// Refuses content that would take the organization's Drives past the quota. Content is
/// counted once however many versions hold it, so a restore, or a write of content the Drives
/// already hold, adds nothing and always fits. The count is taken under a lock, so two writes
/// cannot both pass it.
async fn room_for(cx: &mut Cx, size: i64, hash: BlobHash) -> Result<()> {
    let Some(quota) = cx.drive_quota else {
        return Ok(());
    };
    let (used, held) = cx
        .tenant()
        .lock_drive_usage(Some(hash))
        .await
        .map_err(internal)?;
    if !held && used.saturating_add(size) > quota {
        return Err(Error::conflict(format!(
            "drive_full: the organization's Drives hold {} of their {} MiB of stored content, \
             and this file adds {} MiB; ask the operator to raise GREMLET_DRIVE_QUOTA_MIB",
            mib(used),
            quota / MIB,
            mib(size)
        )));
    }
    Ok(())
}

fn storage(error: impl std::fmt::Display) -> Error {
    internal(error)
}

fn hash_of(row: &DriveFileRow) -> Result<BlobHash> {
    BlobHash::from_bytes(&row.blob_hash)
        .ok_or_else(|| internal("a stored content hash is not 32 bytes"))
}

/// A Drive: its scope, and its identifier once anything was written to it.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct DriveRef {
    /// The Drive's identifier. Null while nothing was ever written to it.
    pub id: Option<DriveId>,
    /// Whose Drive it is.
    pub scope: DriveScope,
    /// The project (prj_…), team (team_…), or member (mem_…) it belongs to. Null for the
    /// organization's.
    pub scope_id: Option<String>,
}

/// Who wrote a version.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Author {
    /// The member who wrote it, or for a team's write the member its run acted for.
    pub member_id: MemberId,
    /// The team whose agent wrote it. Null for a person's write.
    pub team_id: Option<TeamId>,
    /// The handle of the agent that wrote it. Null for a person's write.
    pub agent: Option<String>,
    /// The run it was written in. Null for a person's write.
    pub run_id: Option<RunId>,
}

impl Author {
    fn of(row: &DriveFileRow) -> Self {
        Self {
            member_id: MemberId::from_uuid(row.written_by_member_id),
            team_id: row.written_by_team_id.map(TeamId::from_uuid),
            agent: row.written_by_agent.clone(),
            run_id: row.written_by_run_id.map(RunId::from_uuid),
        }
    }

    fn deleted(row: &DriveFileRow) -> Option<Self> {
        Some(Self {
            member_id: MemberId::from_uuid(row.deleted_by_member_id?),
            team_id: row.deleted_by_team_id.map(TeamId::from_uuid),
            agent: row.deleted_by_agent.clone(),
            run_id: row.deleted_by_run_id.map(RunId::from_uuid),
        })
    }

    fn describe(&self) -> String {
        match (&self.agent, self.team_id) {
            (Some(agent), Some(team)) => format!("the agent {agent} of team {team}"),
            _ => format!("member {}", self.member_id),
        }
    }
}

/// A file in a Drive, described by its current version.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct DriveFile {
    /// The file's identifier.
    pub id: DriveFileId,
    /// The Drive it is in.
    pub drive: DriveRef,
    /// Its path in the Drive, such as notes/plan.md.
    pub path: String,
    /// The current version's size in bytes.
    pub size: i64,
    /// The current version's media type.
    pub media_type: String,
    /// The number of the current version.
    pub version: i32,
    /// When the file was deleted. Null while it is kept.
    pub deleted_at: Option<Timestamp>,
    /// Who deleted it. Null while it is kept.
    pub deleted_by: Option<Author>,
    /// When the file last changed.
    pub updated_at: Timestamp,
    /// Who wrote the current version.
    pub written_by: Author,
    /// A version newer than the one a run started from, which the current version replaced
    /// when the run's workspace was written back. Null otherwise.
    pub replaced_version: Option<i32>,
}

impl DriveFile {
    fn from_row(target: Target, row: &DriveFileRow) -> Self {
        Self {
            id: DriveFileId::from_uuid(row.id),
            drive: target.reference(Some(row.drive_id)),
            path: row.path.clone(),
            size: row.size,
            media_type: row.media_type.clone(),
            version: row.current_version,
            deleted_at: row.deleted_at.map(Into::into),
            deleted_by: Author::deleted(row),
            updated_at: row.updated_at.into(),
            written_by: Author::of(row),
            replaced_version: row.replaced_version,
        }
    }

    fn changed(&self, cx: &mut Cx, target: Target, kind: ChangeKind) -> Result<()> {
        let change = Change::new(
            "drive_file",
            self.id.uuid(),
            kind,
            format!("{} {} {}", self.id, target.scope.as_str(), self.path),
            self,
        )?;
        cx.changed(match (target.scope, target.owner) {
            (DriveScope::Member, Some(member)) => change.for_member(MemberId::from_uuid(member)),
            _ => change,
        });
        Ok(())
    }
}

/// One version of a Drive file. Versions never change.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct DriveFileVersion {
    /// The version's identifier.
    pub id: DriveFileVersionId,
    /// Its number: 1 for the first, then one more for each write, restore, or write-back.
    pub version: i32,
    /// Its size in bytes.
    pub size: i64,
    /// Its media type.
    pub media_type: String,
    /// The SHA-256 of its content, as 64 lowercase hexadecimal digits.
    pub sha256: String,
    /// The version whose content a restore copied. Null for any other write.
    pub restored_from_version: Option<i32>,
    /// A version newer than the one a run started from, which this version replaced when the
    /// run's workspace was written back. Null otherwise. Restore it to bring that content back.
    pub replaced_version: Option<i32>,
    /// For a version a run's write-back wrote: the version the run started from, 0 when the
    /// run made the file. Null for any other write.
    pub started_from_version: Option<i32>,
    /// Who wrote it.
    pub written_by: Author,
    /// When it was written.
    pub created_at: Timestamp,
}

impl DriveFileVersion {
    fn from_row(row: &DriveFileRow) -> Result<Self> {
        Ok(Self {
            id: DriveFileVersionId::from_uuid(row.version_id),
            version: row.version,
            size: row.size,
            media_type: row.media_type.clone(),
            sha256: hash_of(row)?.to_string(),
            restored_from_version: row.restored_from_version,
            replaced_version: row.replaced_version,
            started_from_version: row.started_from_version,
            written_by: Author::of(row),
            created_at: row.version_created_at.into(),
        })
    }
}

/// The Drive a file lives in, when anything was ever written to it.
async fn existing_drive(cx: &mut Cx, target: Target) -> Result<Option<DriveRow>> {
    cx.tenant()
        .find_drive(target.stored())
        .await
        .map_err(internal)
}

fn no_file(path: &str) -> Error {
    Error::not_found(format!("this Drive has no file at {path}"))
}

/// A file the reader may see, at its current version or the one asked for.
async fn find_file(
    cx: &mut Cx,
    target: Target,
    path: &str,
    version: Option<i32>,
) -> Result<DriveFileRow> {
    let drive = existing_drive(cx, target)
        .await?
        .ok_or_else(|| no_file(path))?;
    let reader = reader(cx);
    cx.tenant()
        .get_drive_file(drive.id, path, version, reader)
        .await
        .map_err(internal)?
        .ok_or_else(|| match version {
            Some(version) => Error::not_found(format!("{path} has no version {version}")),
            None => no_file(path),
        })
}

/// Which Drive to list.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DriveListInput {
    /// Whose Drive: organization, project, team, or member.
    pub scope: DriveScope,
    /// The project (prj_…), team (team_…), or member (mem_…). Left out for the organization's
    /// Drive; a team leaves it out to name its own project, itself, or its responsible member,
    /// and a person to name their own member Drive.
    pub scope_id: Option<String>,
    /// Only files whose path starts with this, such as notes/.
    pub prefix: Option<String>,
    /// Include deleted files. Defaults to false.
    pub include_deleted: Option<bool>,
}

/// A Drive's files, by path.
#[derive(Debug, Serialize, JsonSchema)]
pub struct DriveListing {
    /// The Drive.
    pub drive: DriveRef,
    /// Its files with their current versions, by path, at most 1000.
    pub files: Vec<DriveFile>,
    /// True when more files match than the listing holds: narrow it with prefix.
    pub truncated: bool,
}

pub struct DriveList;

impl Operation for DriveList {
    type Input = DriveListInput;
    type Output = DriveListing;

    const DEF: OperationDef = OperationDef {
        name: "drive.list",
        summary: "List a Drive's files",
        description: "Lists the files of a Drive by path, with their current versions and \
            without their content. Every member reads the organization's Drive, a project's or \
            a team's Drive as visible as the project or team, and their own member Drive; no \
            one else reads a member's Drive, but a team you are responsible for can read it, \
            and its runs' transcripts show what it read. A team reads the four Drives of its \
            run: the organization's, its project's, its own, and its responsible member's.",
        http: HttpBinding::get("/v1/drive"),
        capability: Capability::Issues,
        effect: Effect::Read,
        exposure: Exposure::ALL,
        example: r#"{"scope": "organization", "prefix": "notes/"}"#,
    };

    async fn authorize(cx: &mut Cx, input: &Self::Input) -> Result<Decision> {
        resolve(cx, input.scope, input.scope_id.as_deref()).await?;
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let target = resolve(cx, input.scope, input.scope_id.as_deref()).await?;
        let Some(drive) = existing_drive(cx, target).await? else {
            return Ok(DriveListing {
                drive: target.reference(None),
                files: Vec::new(),
                truncated: false,
            });
        };
        let reader = reader(cx);
        let mut rows = cx
            .tenant()
            .list_drive_files(
                drive.id,
                reader,
                input.prefix.as_deref().filter(|prefix| !prefix.is_empty()),
                input.include_deleted.unwrap_or(false),
                LIST_MAX + 1,
            )
            .await
            .map_err(internal)?;
        let truncated = rows.len() > LIST_MAX as usize;
        rows.truncate(LIST_MAX as usize);
        Ok(DriveListing {
            drive: target.reference(Some(drive.id)),
            files: rows
                .iter()
                .map(|row| DriveFile::from_row(target, row))
                .collect(),
            truncated,
        })
    }
}

/// The file to read.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DriveReadInput {
    /// Whose Drive: organization, project, team, or member.
    pub scope: DriveScope,
    /// The project (prj_…), team (team_…), or member (mem_…), as for drive.list.
    pub scope_id: Option<String>,
    /// The file's path, such as notes/plan.md.
    pub path: String,
    /// The version to read. Defaults to the current one.
    pub version: Option<i32>,
}

/// A file with the content of one of its versions.
#[derive(Debug, Serialize, JsonSchema)]
pub struct DriveFileContent {
    /// The file, described by its current version.
    pub file: DriveFile,
    /// The version read.
    pub version: DriveFileVersion,
    /// The content, when it is UTF-8 text. Null otherwise.
    pub text: Option<String>,
    /// The content base64 encoded, when it is not UTF-8 text. Null otherwise.
    pub content_base64: Option<String>,
}

pub struct DriveRead;

impl Operation for DriveRead {
    type Input = DriveReadInput;
    type Output = DriveFileContent;

    const DEF: OperationDef = OperationDef {
        name: "drive.read",
        summary: "Read a Drive file",
        description: "Returns a Drive file with its content, at its current version or the \
            version asked for: as text when it is UTF-8, otherwise base64 encoded. Who reads \
            which Drive is as for drive.list; a team you are responsible for can read your \
            member Drive. A deleted file is read by naming one of its versions. A team reads \
            files of at most 1 MiB this way.",
        http: HttpBinding::get("/v1/drive/file"),
        capability: Capability::Issues,
        effect: Effect::Read,
        exposure: Exposure::ALL,
        example: r#"{"scope": "organization", "path": "notes/plan.md"}"#,
    };

    async fn authorize(cx: &mut Cx, input: &Self::Input) -> Result<Decision> {
        resolve(cx, input.scope, input.scope_id.as_deref()).await?;
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let target = resolve(cx, input.scope, input.scope_id.as_deref()).await?;
        let path = input.path.as_str();
        let row = find_file(cx, target, path, input.version).await?;
        if row.deleted_at.is_some() && input.version.is_none() {
            return Err(Error::not_found(format!(
                "{path} was deleted; read one of its versions with version, or restore it"
            )));
        }
        if cx.principal().team().is_some() && row.size > TEAM_READ_MAX_BYTES {
            return Err(Error::invalid_input(format!(
                "file_too_large: {path} is {} MiB, and a team reads at most 1 MiB through \
                 drive_read; ask a person to split it into smaller files",
                mib(row.size)
            )));
        }
        let hash = hash_of(&row)?;
        let org_id = cx.principal().org_id();
        let bytes = cx
            .blobs()?
            .get(org_id, hash)
            .await
            .map_err(storage)?
            .ok_or_else(|| internal("a Drive file's content is missing from the store"))?;
        let (text, content_base64) = match String::from_utf8(bytes.to_vec()) {
            Ok(text) => (Some(text), None),
            Err(_) => (None, Some(STANDARD.encode(&bytes))),
        };
        let current = if input
            .version
            .is_some_and(|version| version != row.current_version)
        {
            find_file(cx, target, path, None).await?
        } else {
            row.clone()
        };
        Ok(DriveFileContent {
            file: DriveFile::from_row(target, &current),
            version: DriveFileVersion::from_row(&row)?,
            text,
            content_base64,
        })
    }
}

/// The file to write, as its next version.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DriveWriteInput {
    /// Whose Drive: organization, project, team, or member.
    pub scope: DriveScope,
    /// The project (prj_…), team (team_…), or member (mem_…), as for drive.list.
    pub scope_id: Option<String>,
    /// The file's path: relative, 1 to 1024 characters, at most 32 segments separated by /.
    /// The top-level folders rules/, skills/, and memory/ are reserved for context items.
    pub path: String,
    /// The content as text. Give text or content_base64, not both.
    pub text: Option<String>,
    /// The content base64 encoded (standard alphabet), for a file that is not text.
    pub content_base64: Option<String>,
    /// The media type. Defaults to text/markdown for a .md path given as text, text/plain for
    /// other text, and application/octet-stream otherwise.
    pub media_type: Option<String>,
    /// The version you read and changed. When the file's current version is another one, the
    /// write is refused, so you can read it again and merge. 0 means the file must not exist
    /// yet. Left out, the write always becomes the current version.
    pub expected_version: Option<i32>,
}

pub struct DriveWrite;

impl Operation for DriveWrite {
    type Input = DriveWriteInput;
    type Output = DriveFile;

    const DEF: OperationDef = OperationDef {
        name: "drive.write",
        summary: "Write a Drive file",
        description: "Writes a file of 1 byte to 10 MiB into a Drive as its next version; a \
            new path makes a file, and a deleted file comes back. Every earlier version is \
            kept. Give expected_version to refuse the write when someone changed the file since \
            you read it. Owners and admins write the organization's Drive; a member writes a \
            project's or a team's Drive they can see, and their own member Drive, which a team \
            they are responsible for can read. A team's lead writes its own team's Drive and \
            its project's. A media type a browser would run as a page or a script is stored as \
            application/octet-stream.",
        http: HttpBinding::post("/v1/drive/file"),
        capability: Capability::Issues,
        effect: Effect::Write,
        exposure: Exposure::ALL,
        example: r##"{"scope": "organization", "path": "notes/plan.md", "text": "# Plan\n\nShip the Drive first."}"##,
    };

    async fn authorize(cx: &mut Cx, input: &Self::Input) -> Result<Decision> {
        let target = resolve(cx, input.scope, input.scope_id.as_deref()).await?;
        Ok(may_write(cx, target))
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let target = resolve(cx, input.scope, input.scope_id.as_deref()).await?;
        let path = check_path(&input.path)?;
        let (bytes, is_text) = match (input.text, input.content_base64) {
            (Some(text), None) => (text.into_bytes(), true),
            (None, Some(encoded)) => {
                if encoded.len() > FILE_MAX_BYTES.div_ceil(3) * 4 {
                    return Err(Error::invalid_input("the file is larger than 10 MiB"));
                }
                let bytes = STANDARD
                    .decode(encoded.as_bytes())
                    .map_err(|_| Error::invalid_input("content_base64 is not valid base64"))?;
                (bytes, false)
            }
            _ => {
                return Err(Error::invalid_input(
                    "give the content as text or as content_base64, not both",
                ));
            }
        };
        if bytes.is_empty() || bytes.len() > FILE_MAX_BYTES {
            return Err(Error::invalid_input(
                "the file must have between 1 byte and 10 MiB",
            ));
        }
        let media_type = match input.media_type.as_deref().map(str::trim) {
            Some(given) if !given.is_empty() && given.len() <= 255 => storable_media_type(given),
            Some(_) => {
                return Err(Error::invalid_input(
                    "media_type must have 1 to 255 characters",
                ));
            }
            None if is_text && path.ends_with(".md") => "text/markdown".to_owned(),
            None if is_text => "text/plain".to_owned(),
            None => "application/octet-stream".to_owned(),
        };
        let size = i64::try_from(bytes.len()).map_err(internal)?;
        let drive = cx
            .tenant()
            .ensure_drive(Uuid::now_v7(), target.stored())
            .await
            .map_err(internal)?;
        let existing = cx
            .tenant()
            .lock_drive_file(drive.id, path)
            .await
            .map_err(internal)?;
        if let Some(expected) = input.expected_version {
            let current = existing
                .as_ref()
                .filter(|row| row.deleted_at.is_none())
                .map_or(0, |row| row.current_version);
            if expected != current {
                return Err(Error::conflict(match &existing {
                    Some(row) if current > 0 => format!(
                        "drive_conflict: {path} is at version {current}, written by {} at {}, \
                         not version {expected}; read it, merge your change, and write again \
                         with expected_version {current}",
                        Author::of(row).describe(),
                        row.version_created_at
                            .format(&time::format_description::well_known::Rfc3339)
                            .map_err(internal)?,
                    ),
                    _ => format!(
                        "drive_conflict: {path} does not exist, not at version {expected}; \
                         write it with expected_version 0"
                    ),
                }));
            }
        }
        let hash = BlobHash::digest(&bytes);
        room_for(cx, size, hash).await?;
        let org_id = cx.principal().org_id();
        cx.blobs()?
            .put(org_id, hash, bytes.into())
            .await
            .map_err(storage)?;
        let caller = cx.principal().team().cloned();
        let version = NewDriveVersion {
            id: Uuid::now_v7(),
            blob_hash: hash,
            size,
            media_type: &media_type,
            written_by_member_id: cx.principal().member_id().uuid(),
            written_by_team_id: caller.as_ref().map(|caller| caller.team_id.uuid()),
            written_by_agent: caller.as_ref().map(|caller| caller.agent.as_str()),
            written_by_run_id: caller.as_ref().map(|caller| caller.run_id.uuid()),
            restored_from_version: None,
            replaced_version: None,
            started_from_version: None,
        };
        let kind = add_version(cx, drive.id, path, existing, &version).await?;
        let file = DriveFile::from_row(target, &find_file(cx, target, path, None).await?);
        file.changed(cx, target, kind)?;
        Ok(file)
    }
}

/// Adds a version to the locked file, or makes the file with it.
async fn add_version(
    cx: &mut Cx,
    drive: Uuid,
    path: &str,
    existing: Option<DriveFileRow>,
    version: &NewDriveVersion<'_>,
) -> Result<ChangeKind> {
    let existing = match existing {
        Some(row) => row,
        None => {
            let created = cx
                .tenant()
                .create_drive_file(Uuid::now_v7(), drive, path, version)
                .await
                .map_err(internal)?;
            if created {
                return Ok(ChangeKind::Created);
            }
            cx.tenant()
                .lock_drive_file(drive, path)
                .await
                .map_err(internal)?
                .ok_or_else(|| internal("a Drive file vanished while it was written"))?
        }
    };
    cx.tenant()
        .add_drive_file_version(existing.id, existing.current_version, version)
        .await
        .map_err(internal)?;
    Ok(ChangeKind::Updated)
}

/// The file to delete.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DriveDeleteInput {
    /// Whose Drive: organization, project, team, or member.
    pub scope: DriveScope,
    /// The project (prj_…), team (team_…), or member (mem_…), as for drive.list.
    pub scope_id: Option<String>,
    /// The file's path.
    pub path: String,
}

pub struct DriveDelete;

impl Operation for DriveDelete {
    type Input = DriveDeleteInput;
    type Output = DriveFile;

    const DEF: OperationDef = OperationDef {
        name: "drive.delete",
        summary: "Delete a Drive file",
        description: "Deletes a Drive file: it leaves listings, and its versions stay for a \
            person to read and restore. Deleting a deleted file changes nothing. Who may is as \
            for drive.write.",
        http: HttpBinding::post("/v1/drive/file/delete"),
        capability: Capability::Issues,
        effect: Effect::Write,
        exposure: Exposure::ALL,
        example: r#"{"scope": "organization", "path": "notes/old.md"}"#,
    };

    async fn authorize(cx: &mut Cx, input: &Self::Input) -> Result<Decision> {
        let target = resolve(cx, input.scope, input.scope_id.as_deref()).await?;
        Ok(may_write(cx, target))
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let target = resolve(cx, input.scope, input.scope_id.as_deref()).await?;
        let path = check_path(&input.path)?;
        let drive = existing_drive(cx, target)
            .await?
            .ok_or_else(|| no_file(path))?;
        let row = cx
            .tenant()
            .lock_drive_file(drive.id, path)
            .await
            .map_err(internal)?
            .ok_or_else(|| no_file(path))?;
        let caller = cx.principal().team().cloned();
        let by = DriveDeleter {
            member_id: cx.principal().member_id().uuid(),
            team_id: caller.as_ref().map(|caller| caller.team_id.uuid()),
            agent: caller.as_ref().map(|caller| caller.agent.as_str()),
            run_id: caller.as_ref().map(|caller| caller.run_id.uuid()),
        };
        cx.tenant()
            .delete_drive_file(row.id, by)
            .await
            .map_err(internal)?;
        let file = DriveFile::from_row(target, &find_file(cx, target, path, None).await?);
        file.changed(cx, target, ChangeKind::Deleted)?;
        Ok(file)
    }
}

/// The file whose versions to list.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DriveHistoryInput {
    /// Whose Drive: organization, project, team, or member.
    pub scope: DriveScope,
    /// The project (prj_…), team (team_…), or member (mem_…), as for drive.list.
    pub scope_id: Option<String>,
    /// The file's path.
    pub path: String,
    /// How many versions to return, 1 to 100. Defaults to 50.
    #[schemars(range(min = 1, max = 100))]
    pub limit: Option<u32>,
    /// Only versions older than this one: the next_before_version of the previous page.
    pub before_version: Option<i32>,
}

/// A file's versions, newest first.
#[derive(Debug, Serialize, JsonSchema)]
pub struct DriveHistory {
    /// The file, described by its current version.
    pub file: DriveFile,
    /// Its versions, newest first.
    pub versions: Vec<DriveFileVersion>,
    /// Pass as before_version to get older versions. Null on the last page.
    pub next_before_version: Option<i32>,
}

pub struct DriveHistoryGet;

impl Operation for DriveHistoryGet {
    type Input = DriveHistoryInput;
    type Output = DriveHistory;

    const DEF: OperationDef = OperationDef {
        name: "drive.history",
        summary: "List a Drive file's versions",
        description: "Lists a Drive file's versions, newest first: who wrote each, when, its \
            size and hash, the version a restore copied, and the newer version a run's \
            write-back replaced. A deleted file keeps its history. Who reads which Drive is as \
            for drive.list. Read a version's content with drive.read and its version.",
        http: HttpBinding::get("/v1/drive/file/history"),
        capability: Capability::Issues,
        effect: Effect::Read,
        exposure: Exposure::ALL,
        example: r#"{"scope": "organization", "path": "notes/plan.md"}"#,
    };

    async fn authorize(cx: &mut Cx, input: &Self::Input) -> Result<Decision> {
        resolve(cx, input.scope, input.scope_id.as_deref()).await?;
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let target = resolve(cx, input.scope, input.scope_id.as_deref()).await?;
        let limit = input.limit.unwrap_or(50);
        if !(1..=100).contains(&limit) {
            return Err(Error::invalid_input("limit must be 1 to 100"));
        }
        let row = find_file(cx, target, &input.path, None).await?;
        let reader = reader(cx);
        let mut versions = cx
            .tenant()
            .drive_file_versions(row.id, reader, input.before_version, i64::from(limit) + 1)
            .await
            .map_err(internal)?;
        let more = versions.len() > limit as usize;
        versions.truncate(limit as usize);
        Ok(DriveHistory {
            file: DriveFile::from_row(target, &row),
            next_before_version: versions.last().filter(|_| more).map(|row| row.version),
            versions: versions
                .iter()
                .map(DriveFileVersion::from_row)
                .collect::<Result<_>>()?,
        })
    }
}

/// The file to restore, and the version whose content becomes current.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DriveRestoreInput {
    /// Whose Drive: organization, project, team, or member.
    pub scope: DriveScope,
    /// The project (prj_…), team (team_…), or member (mem_…), as for drive.list.
    pub scope_id: Option<String>,
    /// The file's path.
    pub path: String,
    /// The version whose content becomes the next version.
    pub version: i32,
}

pub struct DriveRestore;

impl Operation for DriveRestore {
    type Input = DriveRestoreInput;
    type Output = DriveFile;

    const DEF: OperationDef = OperationDef {
        name: "drive.restore",
        summary: "Restore a Drive file's version",
        description: "Adds a new version of a Drive file with the content of an earlier one; \
            nothing is rewritten, and a deleted file comes back. People only, as they may \
            write the Drive.",
        http: HttpBinding::post("/v1/drive/file/restore"),
        capability: Capability::Issues,
        effect: Effect::Write,
        exposure: PEOPLE,
        example: r#"{"scope": "organization", "path": "notes/plan.md", "version": 1}"#,
    };

    async fn authorize(cx: &mut Cx, input: &Self::Input) -> Result<Decision> {
        let target = resolve(cx, input.scope, input.scope_id.as_deref()).await?;
        Ok(may_write(cx, target))
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let target = resolve(cx, input.scope, input.scope_id.as_deref()).await?;
        let path = check_path(&input.path)?;
        let drive = existing_drive(cx, target)
            .await?
            .ok_or_else(|| no_file(path))?;
        let current = cx
            .tenant()
            .lock_drive_file(drive.id, path)
            .await
            .map_err(internal)?
            .ok_or_else(|| no_file(path))?;
        let earlier = find_file(cx, target, path, Some(input.version)).await?;
        room_for(cx, earlier.size, hash_of(&earlier)?).await?;
        let version = NewDriveVersion {
            id: Uuid::now_v7(),
            blob_hash: hash_of(&earlier)?,
            size: earlier.size,
            media_type: &earlier.media_type,
            written_by_member_id: cx.principal().member_id().uuid(),
            written_by_team_id: None,
            written_by_agent: None,
            written_by_run_id: None,
            restored_from_version: Some(earlier.version),
            replaced_version: None,
            started_from_version: None,
        };
        cx.tenant()
            .add_drive_file_version(current.id, current.current_version, &version)
            .await
            .map_err(internal)?;
        let file = DriveFile::from_row(target, &find_file(cx, target, path, None).await?);
        file.changed(cx, target, ChangeKind::Updated)?;
        Ok(file)
    }
}

/// No input: the organization's figures.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DriveUsageInput {}

/// How full the organization's Drives are.
#[derive(Debug, Serialize, JsonSchema)]
pub struct DriveUsage {
    /// The bytes of the content every Drive of the organization keeps, in every version, each
    /// content counted once however many versions hold it.
    pub used_bytes: i64,
    /// The most they may hold, as the operator set it. Null when there is no limit.
    pub quota_bytes: Option<i64>,
}

pub struct DriveUsageGet;

impl Operation for DriveUsageGet {
    type Input = DriveUsageInput;
    type Output = DriveUsage;

    const DEF: OperationDef = OperationDef {
        name: "drive.usage",
        summary: "Read how full the Drives are",
        description: "Returns the bytes the organization's Drives keep and the quota the \
            operator set, if any. Content is counted once however many versions or files hold \
            it, and deleting a file frees nothing, because its versions stay restorable; a \
            restore, or a write of content already kept, adds nothing. A write that would add \
            more than the quota leaves is refused with drive_full.",
        http: HttpBinding::get("/v1/drive/usage"),
        capability: Capability::Issues,
        effect: Effect::Read,
        exposure: Exposure::ALL,
        example: "{}",
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, _: Self::Input) -> Result<Self::Output> {
        let (used_bytes, _) = cx.tenant().drive_usage(None).await.map_err(internal)?;
        Ok(DriveUsage {
            used_bytes,
            quota_bytes: cx.drive_quota,
        })
    }
}
