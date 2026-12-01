//! Team memory (architecture section 20.9, CTX-11, CTX-12): entries a team's lead writes for
//! itself without approval, and people read, edit, delete, restore, and pin. An entry is a
//! context item of kind `memory` owned by a team and addressed to its lead; versions never
//! change, and a delete archives.

use gremlet_core::context::LEAD;
use gremlet_core::id::{RuleId, RunId, TeamId};
use gremlet_core::model::{LoadMode, OwnerType};
use gremlet_core::timestamp::Timestamp;
use gremlet_core::{Error, Result};
use gremlet_db::{NewRuleVersion, RuleFilter, RuleRow, unique_violation};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use uuid::Uuid;

use super::agent::member_of;
use super::rule::{Owner, Rule, check_description, may_edit, reload, unchanged, viewer};
use super::structure::{check_slug, decode_cursor, encode_cursor, sees_private};
use super::worker::limit;
use crate::operation::{
    Capability, ChangeKind, Cx, Decision, Effect, Exposure, HttpBinding, Operation, OperationDef,
};
use crate::platform::internal;

const MEMORY: &str = "memory";

/// The most entries a team keeps at once; deleted entries do not count.
const MEMORY_ENTRIES_PER_TEAM: i64 = 200;

/// The largest body of a memory entry.
const MEMORY_BODY_LIMIT_BYTES: usize = 8 * 1024;

/// Restoring is for people: a team's delete is final for the team (section 20.9).
const PEOPLE: Exposure = Exposure {
    api: true,
    mcp_remote: true,
    mcp_injected: false,
    cli: true,
};

fn owner(team: TeamId) -> Owner {
    Owner {
        owner_type: OwnerType::Team,
        project_id: None,
        team_id: Some(team.uuid()),
        member_id: None,
    }
}

/// The team whose memory a call reaches: a team's own, or the one a person names.
fn target(cx: &Cx, team_id: Option<TeamId>) -> Result<TeamId> {
    match (cx.principal().team(), team_id) {
        (Some(caller), _) => Ok(caller.team_id),
        (None, Some(team)) => Ok(team),
        (None, None) => Err(Error::invalid_input("name the team with team_id")),
    }
}

/// A team reaches its own memory through its lead, or a roster entry granted the tool (MCP-11):
/// a subagent learns from memory what the lead's brief passes on (D48). A person reads the
/// memory of a team they can see and edits it as they may edit the team's rules.
async fn may(cx: &mut Cx, team_id: Option<TeamId>, tool: &str, edit: bool) -> Result<Decision> {
    if let Some(caller) = cx.principal().team() {
        if team_id.is_some_and(|team| team != caller.team_id) {
            return Ok(Decision::Deny(
                "a team reads and writes its own memory only".to_owned(),
            ));
        }
        if !(caller.lead || caller.extra_tools.iter().any(|extra| extra == tool)) {
            return Ok(Decision::Deny(
                "team memory is the lead's: a subagent gets what the lead's brief passes on"
                    .to_owned(),
            ));
        }
        return Ok(Decision::Allow);
    }
    let team = target(cx, team_id)?;
    if edit {
        return may_edit(cx, owner(team)).await;
    }
    let see_private = sees_private(cx);
    cx.tenant()
        .get_team(team.uuid(), see_private)
        .await
        .map_err(internal)?
        .ok_or_else(|| Error::not_found("no team has this id"))?;
    Ok(Decision::Allow)
}

/// The entry with this key, locked for a new version.
async fn lock_entry(cx: &mut Cx, team: TeamId, key: &str) -> Result<Option<RuleRow>> {
    cx.tenant()
        .lock_rule_by_key(owner(team).stored(), MEMORY, key)
        .await
        .map_err(internal)
}

fn not_found() -> Error {
    Error::not_found("the team has no memory entry with this key")
}

/// Counts the team's entries under a lock, and refuses one more past the limit.
async fn room_for_one(cx: &mut Cx, team: TeamId) -> Result<()> {
    let count = cx
        .tenant()
        .lock_team_memory(team.uuid())
        .await
        .map_err(internal)?;
    if count >= MEMORY_ENTRIES_PER_TEAM {
        return Err(Error::conflict(format!(
            "the team keeps {MEMORY_ENTRIES_PER_TEAM} memory entries, the most it may; delete \
             one it no longer needs, or write into an existing key"
        )));
    }
    Ok(())
}

/// One line of a team's memory: what an index shows, without the body.
#[derive(Debug, Serialize, JsonSchema)]
pub struct MemoryEntry {
    /// The entry's identifier.
    pub id: RuleId,
    /// The owning team.
    pub team_id: TeamId,
    /// The key, unique in the team's memory.
    pub key: String,
    /// One line: the entry's line in the lead's index.
    pub description: String,
    /// True when a person pinned the entry: its body is in the lead's standing context. False:
    /// the lead's index lists it and the lead reads it when needed.
    pub pinned: bool,
    /// The body's size in bytes.
    pub size_bytes: usize,
    /// The number of the current version.
    pub current_version: i32,
    /// The run whose team wrote the current version. Null when a person wrote it.
    pub written_by_run_id: Option<RunId>,
    /// When the entry last changed.
    pub updated_at: Timestamp,
    /// When the entry was deleted. Null while it is kept.
    pub archived_at: Option<Timestamp>,
}

impl MemoryEntry {
    fn from_row(row: RuleRow) -> Result<Self> {
        Ok(Self {
            id: RuleId::from_uuid(row.id),
            team_id: TeamId::from_uuid(
                row.team_id
                    .ok_or_else(|| Error::internal("a memory entry without a team"))?,
            ),
            key: row.key,
            description: row.description,
            pinned: row.load_mode == LoadMode::Always.as_str(),
            size_bytes: row.body.len(),
            current_version: row.current_version,
            written_by_run_id: row.author_run_id.map(RunId::from_uuid),
            updated_at: row.updated_at.into(),
            archived_at: row.archived_at.map(Into::into),
        })
    }
}

/// Whose memory to list.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MemoryListInput {
    /// The team. A team's own call leaves it out; a person names it.
    pub team_id: Option<TeamId>,
    /// Include deleted entries. Defaults to false.
    pub include_archived: Option<bool>,
    /// How many entries to return, 1 to 200. Defaults to 50.
    #[schemars(range(min = 1, max = 200))]
    pub limit: Option<u32>,
    /// The next_cursor of the previous page.
    pub cursor: Option<String>,
}

/// One page of a team's memory, newest first.
#[derive(Debug, Serialize, JsonSchema)]
pub struct MemoryPage {
    /// The entries on this page, without their bodies.
    pub items: Vec<MemoryEntry>,
    /// Pass as cursor to get the next page. Null on the last page.
    pub next_cursor: Option<String>,
}

pub struct MemoryList;

impl Operation for MemoryList {
    type Input = MemoryListInput;
    type Output = MemoryPage;

    const DEF: OperationDef = OperationDef {
        name: "memory.list",
        summary: "List team memory",
        description: "Lists a team's memory entries, newest first, with their keys and one-line \
            descriptions and without their bodies; read a body with memory.get. An entry \
            written during a run is listed at once. A team lists its own memory through its \
            lead; a person lists the memory of a team they can see. Pages with next_cursor.",
        http: HttpBinding::get("/v1/memory"),
        capability: Capability::Issues,
        effect: Effect::Read,
        exposure: Exposure::ALL,
        example: r#"{"team_id": "team_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"}"#,
    };

    async fn authorize(cx: &mut Cx, input: &Self::Input) -> Result<Decision> {
        may(cx, input.team_id, &Self::DEF.tool_name(), false).await
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let team = target(cx, input.team_id)?;
        let limit = limit(input.limit)?;
        let before = input
            .cursor
            .as_deref()
            .map(decode_cursor::<RuleId>)
            .transpose()?;
        let filter = RuleFilter {
            kind: Some(MEMORY.to_owned()),
            owner_type: Some(OwnerType::Team.as_str().to_owned()),
            team_id: Some(team.uuid()),
            include_archived: input.include_archived.unwrap_or(false),
            ..RuleFilter::default()
        };
        let viewer = viewer(cx);
        let mut rows = cx
            .tenant()
            .list_rules(
                &filter,
                viewer,
                before.map(RuleId::uuid),
                i64::from(limit) + 1,
            )
            .await
            .map_err(internal)?;
        let more = rows.len() > limit as usize;
        rows.truncate(limit as usize);
        let next_cursor = rows
            .last()
            .filter(|_| more)
            .map(|row| encode_cursor(RuleId::from_uuid(row.id)));
        Ok(MemoryPage {
            items: rows
                .into_iter()
                .map(MemoryEntry::from_row)
                .collect::<Result<_>>()?,
            next_cursor,
        })
    }
}

/// The entry to read.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MemoryGetInput {
    /// The team. A team's own call leaves it out; a person names it.
    pub team_id: Option<TeamId>,
    /// The entry's key.
    pub key: String,
    /// The version to read. Defaults to the current one.
    pub version: Option<i32>,
}

pub struct MemoryGet;

impl Operation for MemoryGet {
    type Input = MemoryGetInput;
    type Output = Rule;

    const DEF: OperationDef = OperationDef {
        name: "memory.get",
        summary: "Read a memory entry",
        description: "Returns a team's memory entry by key with its body, at its current version \
            or the version asked for. A team reads its own entries through its lead, and a \
            deleted entry is not found for it; a person reads the entries of a team they can \
            see, deleted ones included.",
        http: HttpBinding::get("/v1/memory/{key}"),
        capability: Capability::Issues,
        effect: Effect::Read,
        exposure: Exposure::ALL,
        example: r#"{"team_id": "team_019ad6a0c3e47b2a9f1d5e8c4b7a6d30", "key": "decisions"}"#,
    };

    async fn authorize(cx: &mut Cx, input: &Self::Input) -> Result<Decision> {
        may(cx, input.team_id, &Self::DEF.tool_name(), false).await
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let team = target(cx, input.team_id)?;
        let id = cx
            .tenant()
            .rule_id_by_key(owner(team).stored(), MEMORY, input.key.trim())
            .await
            .map_err(internal)?
            .ok_or_else(not_found)?;
        let viewer = viewer(cx);
        let row = cx
            .tenant()
            .get_rule(id, input.version, viewer)
            .await
            .map_err(internal)?
            .ok_or_else(|| match input.version {
                Some(_) => Error::not_found("the entry has no version with this number"),
                None => not_found(),
            })?;
        if row.archived_at.is_some() && cx.principal().team().is_some() {
            return Err(not_found());
        }
        Rule::from_row(row)
    }
}

/// An entry to create, or the next version of the entry with this key.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MemoryWriteInput {
    /// The team. A team's own call leaves it out; a person names it.
    pub team_id: Option<TeamId>,
    /// 1 to 60 lowercase letters, digits, and single hyphens, unique in the team's memory.
    pub key: String,
    /// One line of 1 to 200 characters: the entry's line in the lead's index.
    pub description: String,
    /// The text, at most 8 KiB. Markdown.
    pub body: String,
    /// People only. True pins the entry: its body joins the lead's standing context. False
    /// unpins it. Left out, a person's edit keeps the entry as it was; a team's write always
    /// leaves the entry unpinned.
    pub pinned: Option<bool>,
}

pub struct MemoryWrite;

impl Operation for MemoryWrite {
    type Input = MemoryWriteInput;
    type Output = Rule;

    const DEF: OperationDef = OperationDef {
        name: "memory.write",
        summary: "Write a memory entry",
        description: "Creates a team's memory entry, or adds the next version of the entry with \
            the same key; a deleted entry comes back. No approval is needed (CTX-12). The entry \
            reaches the lead's index from the next run, by its description, and its body is \
            read with memory.get. A team keeps at most 200 entries of 8 KiB. A team writes its \
            own memory through its lead, and its write always leaves the entry unpinned; only a \
            person pins an entry into the lead's standing context. A person edits the memory of \
            a team whose rules they may edit.",
        http: HttpBinding::post("/v1/memory/{key}"),
        capability: Capability::Issues,
        effect: Effect::Write,
        exposure: Exposure::ALL,
        example: r#"{"team_id": "team_019ad6a0c3e47b2a9f1d5e8c4b7a6d30", "key": "decisions", "description": "Decisions the team made and why", "body": "Errors are thiserror enums per crate."}"#,
    };

    async fn authorize(cx: &mut Cx, input: &Self::Input) -> Result<Decision> {
        if cx.principal().team().is_some() && input.pinned.is_some() {
            return Ok(Decision::Deny(
                "only a person pins or unpins a memory entry".to_owned(),
            ));
        }
        may(cx, input.team_id, &Self::DEF.tool_name(), true).await
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let team = target(cx, input.team_id)?;
        let key = check_slug("key", &input.key)?;
        let description = check_description(&input.description)?;
        if input.body.trim().is_empty() {
            return Err(Error::invalid_input("body is required"));
        }
        if input.body.len() > MEMORY_BODY_LIMIT_BYTES {
            return Err(Error::invalid_input(format!(
                "body must be at most {MEMORY_BODY_LIMIT_BYTES} bytes"
            )));
        }
        let run = cx.principal().team().map(|caller| caller.run_id);
        let existing = lock_entry(cx, team, key).await?;
        let pinned = match (run, input.pinned, &existing) {
            (Some(_), _, _) | (None, None, None) => false,
            (None, Some(pinned), _) => pinned,
            (None, None, Some(row)) => row.load_mode == LoadMode::Always.as_str(),
        };
        let load_mode = if pinned {
            LoadMode::Always
        } else {
            LoadMode::Index
        };
        let selector = json!({ "roles": [LEAD] });
        let version = NewRuleVersion {
            description,
            selector: &selector,
            load_mode: load_mode.as_str(),
            enabled: true,
            body: &input.body,
            restored_from_version: None,
            author_member_id: member_of(cx).uuid(),
            author_run_id: run.map(RunId::uuid),
        };
        let (id, kind) = match existing {
            Some(row) if unchanged(&row, &version) => (row.id, ChangeKind::Updated),
            Some(row) => {
                if row.archived_at.is_some() {
                    room_for_one(cx, team).await?;
                }
                cx.tenant()
                    .add_rule_version(row.id, &version)
                    .await
                    .map_err(internal)?;
                (row.id, ChangeKind::Updated)
            }
            None => {
                room_for_one(cx, team).await?;
                let id = Uuid::now_v7();
                cx.tenant()
                    .insert_rule(id, MEMORY, owner(team).stored(), key, &version)
                    .await
                    .map_err(|error| match unique_violation(&error) {
                        Some("context_item_owner_key") => {
                            Error::conflict("an entry with this key was just written; try again")
                        }
                        _ => internal(error),
                    })?;
                (id, ChangeKind::Created)
            }
        };
        let entry = reload(cx, id).await?;
        entry.changed(cx, kind)?;
        Ok(entry)
    }
}

/// The entry to delete.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MemoryDeleteInput {
    /// The team. A team's own call leaves it out; a person names it.
    pub team_id: Option<TeamId>,
    /// The entry's key.
    pub key: String,
}

pub struct MemoryDelete;

impl Operation for MemoryDelete {
    type Input = MemoryDeleteInput;
    type Output = Rule;

    const DEF: OperationDef = OperationDef {
        name: "memory.delete",
        summary: "Delete a memory entry",
        description: "Archives a team's memory entry: it leaves the lead's index from the next \
            run, and its versions stay for a person to restore. Deleting a deleted entry \
            changes nothing. A team deletes its own entries through its lead; a person deletes \
            the entries of a team whose rules they may edit.",
        http: HttpBinding::post("/v1/memory/{key}/delete"),
        capability: Capability::Issues,
        effect: Effect::Write,
        exposure: Exposure::ALL,
        example: r#"{"team_id": "team_019ad6a0c3e47b2a9f1d5e8c4b7a6d30", "key": "decisions"}"#,
    };

    async fn authorize(cx: &mut Cx, input: &Self::Input) -> Result<Decision> {
        may(cx, input.team_id, &Self::DEF.tool_name(), true).await
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let team = target(cx, input.team_id)?;
        let row = lock_entry(cx, team, input.key.trim())
            .await?
            .ok_or_else(not_found)?;
        cx.tenant().archive_rule(row.id).await.map_err(internal)?;
        let entry = reload(cx, row.id).await?;
        entry.changed(cx, ChangeKind::Updated)?;
        Ok(entry)
    }
}

/// The entry to restore, and the version whose content becomes current.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MemoryRestoreInput {
    /// The team.
    pub team_id: TeamId,
    /// The entry's key.
    pub key: String,
    /// The version to restore. Defaults to the current one, which brings a deleted entry back
    /// as it was.
    pub version: Option<i32>,
}

pub struct MemoryRestore;

impl Operation for MemoryRestore {
    type Input = MemoryRestoreInput;
    type Output = Rule;

    const DEF: OperationDef = OperationDef {
        name: "memory.restore",
        summary: "Restore a memory entry",
        description: "Adds a new version of a team's memory entry with the content of an \
            earlier one, its pin included; nothing is rewritten, and a deleted entry comes \
            back. People only, as they may edit the team's rules.",
        http: HttpBinding::post("/v1/memory/{key}/restore"),
        capability: Capability::Teams,
        effect: Effect::Write,
        exposure: PEOPLE,
        example: r#"{"team_id": "team_019ad6a0c3e47b2a9f1d5e8c4b7a6d30", "key": "decisions"}"#,
    };

    async fn authorize(cx: &mut Cx, input: &Self::Input) -> Result<Decision> {
        may(cx, Some(input.team_id), &Self::DEF.tool_name(), true).await
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let team = input.team_id;
        let current = lock_entry(cx, team, input.key.trim())
            .await?
            .ok_or_else(not_found)?;
        let viewer = viewer(cx);
        let earlier = cx
            .tenant()
            .get_rule(
                current.id,
                Some(input.version.unwrap_or(current.version)),
                viewer,
            )
            .await
            .map_err(internal)?
            .ok_or_else(|| Error::not_found("the entry has no version with this number"))?;
        if current.archived_at.is_some() {
            room_for_one(cx, team).await?;
        }
        cx.tenant()
            .add_rule_version(
                current.id,
                &NewRuleVersion {
                    description: &earlier.description,
                    selector: &earlier.selector,
                    load_mode: &earlier.load_mode,
                    enabled: earlier.enabled,
                    body: &earlier.body,
                    restored_from_version: Some(earlier.version),
                    author_member_id: viewer.member_id,
                    author_run_id: None,
                },
            )
            .await
            .map_err(internal)?;
        let entry = reload(cx, current.id).await?;
        entry.changed(cx, ChangeKind::Updated)?;
        Ok(entry)
    }
}
