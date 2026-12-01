//! Context rules and the effective-context view (architecture sections 20.3, 20.10, and
//! 20.11). Who may edit a rule follows its owner (CTX-2); reading follows what the caller can
//! see, and a member's own rules are read by that member only.

use gremlet_core::context::{
    AgentExplanation, BODY_LIMIT_BYTES, DESCRIPTION_LIMIT_CHARS, Selector,
};
use gremlet_core::id::{IssueId, MemberId, ProjectId, RuleId, RunId, TeamId};
use gremlet_core::model::{ContextKind, LoadMode, OwnerType, Role, RuleSource};
use gremlet_core::timestamp::Timestamp;
use gremlet_core::{Error, Result};
use gremlet_db::{
    NewRuleVersion, RuleFilter, RuleOwner, RuleRow, RuleViewer, Sight, unique_violation,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use super::agent::member_of;
use super::issue::find_row;
use super::structure::{check_slug, decode_cursor, encode_cursor, sight};
use super::worker::limit;
use crate::context::{TeamContext, compile_team};
use crate::operation::{
    Audience, Capability, Change, ChangeKind, Cx, Decision, Effect, Exposure, HttpBinding,
    Operation, OperationDef,
};
use crate::platform::internal;
use crate::runs::repository_name;

const RULE: &str = "rule";

/// One version of a rule. Versions never change; an edit or a rollback adds one.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct RuleVersion {
    /// The version number, from 1.
    pub version: i32,
    /// One line, at most 200 characters: the rule's line in an index.
    pub description: String,
    /// Who gets the rule: disciplines, teams, roles, labels, and paths.
    pub selector: Value,
    /// How the rule reaches an agent: always, index, or trigger.
    pub load_mode: LoadMode,
    /// False: the rule switches off broader rules with its key in its owner's scope.
    pub enabled: bool,
    /// The rule's text. Markdown.
    pub body: String,
    /// The body's size in bytes.
    pub size_bytes: usize,
    /// The version a rollback copied, if this version is one.
    pub restored_from_version: Option<i32>,
    /// The member who wrote this version, or for a team's write the run's responsible member.
    pub author_member_id: Option<MemberId>,
    /// The run whose team wrote this version. Null when a person wrote it.
    pub author_run_id: Option<RunId>,
    /// When this version was written.
    pub created_at: Timestamp,
    /// For a repository rule: the default-branch commit this version was read at.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_commit: Option<String>,
}

/// A rule: an addressed piece of context with an owner, a selector, and a load mode.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Rule {
    /// The rule's identifier.
    pub id: RuleId,
    /// `rule`, or `memory` for a memory entry.
    pub kind: ContextKind,
    /// Who owns the rule: organization, project, team, or member.
    pub owner_type: OwnerType,
    /// The owning project, for a project rule.
    pub project_id: Option<ProjectId>,
    /// The owning team, for a team rule.
    pub team_id: Option<TeamId>,
    /// The owning member, for a member's own rule.
    pub member_id: Option<MemberId>,
    /// The key, unique per owner and kind; a narrower owner's rule with the same key replaces it.
    pub key: String,
    /// Where the rule comes from.
    pub source: RuleSource,
    /// For a repository rule: its file in the repository.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// The number of the current version.
    pub current_version: i32,
    /// The version this response shows: the current one unless another was asked for.
    pub version: RuleVersion,
    /// When the rule was created.
    pub created_at: Timestamp,
    /// When the rule last changed.
    pub updated_at: Timestamp,
    /// When the rule was archived. Null while it applies.
    pub archived_at: Option<Timestamp>,
}

impl Rule {
    pub(super) fn from_row(row: RuleRow) -> Result<Self> {
        Ok(Self {
            id: RuleId::from_uuid(row.id),
            kind: row.kind.parse().map_err(internal)?,
            owner_type: row.owner_type.parse().map_err(internal)?,
            project_id: row.project_id.map(ProjectId::from_uuid),
            team_id: row.team_id.map(TeamId::from_uuid),
            member_id: row.member_id.map(MemberId::from_uuid),
            key: row.key,
            source: row.source.parse().map_err(internal)?,
            path: row.path,
            current_version: row.current_version,
            version: RuleVersion {
                version: row.version,
                description: row.description,
                selector: row.selector,
                load_mode: row.load_mode.parse().map_err(internal)?,
                enabled: row.enabled,
                size_bytes: row.body.len(),
                body: row.body,
                restored_from_version: row.restored_from_version,
                author_member_id: row.author_member_id.map(MemberId::from_uuid),
                author_run_id: row.author_run_id.map(RunId::from_uuid),
                created_at: row.version_created_at.into(),
                source_commit: row.source_commit,
            },
            created_at: row.created_at.into(),
            updated_at: row.updated_at.into(),
            archived_at: row.archived_at.map(Into::into),
        })
    }

    pub(super) fn changed(&self, cx: &mut Cx, kind: ChangeKind) -> Result<()> {
        let audience = match (self.project_id, self.team_id, self.member_id) {
            (_, Some(team), _) => Audience::team(team),
            (Some(project), None, _) => Audience::project(project),
            (None, None, Some(member)) => Audience::member(member),
            (None, None, None) => Audience::organization(),
        };
        cx.changed(Change::new(
            "rule",
            self.id.uuid(),
            kind,
            format!("{} {} {}", self.id, self.owner_type, self.key),
            self,
            audience,
        )?);
        Ok(())
    }
}

pub(super) fn viewer(cx: &Cx) -> RuleViewer {
    RuleViewer {
        member_id: member_of(cx).uuid(),
        sight: sight(cx),
    }
}

/// A rule's owner, as the caller named it or as it is stored.
#[derive(Debug, Clone, Copy)]
pub(super) struct Owner {
    pub(super) owner_type: OwnerType,
    pub(super) project_id: Option<Uuid>,
    pub(super) team_id: Option<Uuid>,
    pub(super) member_id: Option<Uuid>,
}

impl Owner {
    fn of(row: &RuleRow) -> Result<Self> {
        Ok(Self {
            owner_type: row.owner_type.parse().map_err(internal)?,
            project_id: row.project_id,
            team_id: row.team_id,
            member_id: row.member_id,
        })
    }

    pub(super) fn stored(&self) -> RuleOwner<'static> {
        RuleOwner {
            owner_type: self.owner_type.as_str(),
            project_id: self.project_id,
            team_id: self.team_id,
            member_id: self.member_id,
        }
    }
}

fn allow_if(allowed: bool, reason: &str) -> Decision {
    if allowed {
        Decision::Allow
    } else {
        Decision::Deny(reason.to_owned())
    }
}

/// Who may edit a rule follows its owner (CTX-2). An owner the caller cannot see is not found.
/// A team proposes by its own grants, never by the role of the member it acts for: the
/// organization's rules with `teams.manage`, a project's with `projects.manage`, and only its
/// own team's rules through its lead. The change runs once the issue's responsible member
/// approves it (D49).
pub(super) async fn may_edit(cx: &mut Cx, owner: Owner) -> Result<Decision> {
    let sight = &sight(cx);
    if let Some(caller) = cx.principal().team() {
        let holds = |capability: Capability| {
            caller
                .groups
                .iter()
                .any(|group| group == capability.as_str())
        };
        let (own, lead) = (caller.team_id, caller.lead);
        let (teams, projects) = (holds(Capability::Teams), holds(Capability::Projects));
        return Ok(match owner.owner_type {
            OwnerType::Member => Decision::Deny(
                "a team proposes rules for the organization, a project, or a team, never a \
                 member's own rules"
                    .to_owned(),
            ),
            OwnerType::Organization => allow_if(
                teams,
                "a team needs the teams.manage grant to edit the organization's rules",
            ),
            OwnerType::Project => {
                visible_owner(cx, owner, sight).await?;
                allow_if(
                    projects,
                    "a team needs the projects.manage grant to edit a project's rules",
                )
            }
            OwnerType::Team => {
                visible_owner(cx, owner, sight).await?;
                allow_if(
                    owner.team_id == Some(own.uuid()) && lead,
                    "a team edits only its own rules, through its lead",
                )
            }
        });
    }
    let (role, member_id) = (cx.principal().role(), cx.principal().member_id());
    let manager = matches!(role, Role::Owner | Role::Admin);
    Ok(match owner.owner_type {
        OwnerType::Organization => allow_if(
            manager,
            "only owners and admins edit the organization's rules",
        ),
        OwnerType::Project => {
            let id = owner
                .project_id
                .ok_or_else(|| Error::internal("no project"))?;
            cx.tenant()
                .get_project(id, sight)
                .await
                .map_err(internal)?
                .ok_or_else(|| Error::not_found("no project has this id"))?;
            allow_if(manager, "only owners and admins edit a project's rules")
        }
        OwnerType::Team => {
            let id = owner.team_id.ok_or_else(|| Error::internal("no team"))?;
            let team = cx
                .tenant()
                .get_team(id, sight)
                .await
                .map_err(internal)?
                .ok_or_else(|| Error::not_found("no team has this id"))?;
            allow_if(
                manager || team.responsible_member_id == member_id.uuid(),
                "only the team's responsible member, owners, and admins edit a team's rules",
            )
        }
        OwnerType::Member => allow_if(
            owner.member_id == Some(member_id.uuid()),
            "only a member edits their own rules",
        ),
    })
}

/// Refuses a project or team owner the caller cannot see as not found.
async fn visible_owner(cx: &mut Cx, owner: Owner, sight: &Sight) -> Result<()> {
    match (owner.project_id, owner.team_id) {
        (_, Some(team)) => cx
            .tenant()
            .get_team(team, sight)
            .await
            .map_err(internal)?
            .map(|_| ())
            .ok_or_else(|| Error::not_found("no team has this id")),
        (Some(project), None) => cx
            .tenant()
            .get_project(project, sight)
            .await
            .map_err(internal)?
            .map(|_| ())
            .ok_or_else(|| Error::not_found("no project has this id")),
        (None, None) => Err(Error::internal("no project or team")),
    }
}

/// Loads a rule of kind `rule` the caller may see, for a change.
/// A repository rule changes only by a change to its file on the default branch (section 20.3).
fn written_here(row: &RuleRow) -> Result<()> {
    if row.source == RuleSource::Repository.as_str() {
        return Err(Error::invalid_input(
            "this rule is read from a file in the project's repository; change or delete the file \
             on the default branch, or write a platform rule with the same key to replace it",
        ));
    }
    Ok(())
}

async fn visible_rule(cx: &mut Cx, id: RuleId) -> Result<RuleRow> {
    let viewer = viewer(cx);
    cx.tenant()
        .get_rule(id.uuid(), None, &viewer)
        .await
        .map_err(internal)?
        .filter(|row| row.kind == RULE)
        .ok_or_else(|| Error::not_found("no rule has this id"))
}

pub(super) async fn reload(cx: &mut Cx, id: Uuid) -> Result<Rule> {
    let row = cx
        .tenant()
        .lock_rule(id)
        .await
        .map_err(internal)?
        .ok_or_else(|| Error::internal("a rule just written is missing"))?;
    Rule::from_row(row)
}

/// The rule to read.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RuleGetInput {
    /// The rule's identifier.
    pub rule_id: RuleId,
    /// The version to read. Defaults to the current one.
    pub version: Option<i32>,
}

pub struct RuleGet;

impl Operation for RuleGet {
    type Input = RuleGetInput;
    type Output = Rule;

    const DEF: OperationDef = OperationDef {
        name: "rule.get",
        summary: "Read a rule",
        description: "Returns a rule with its current version, or with the version asked for. \
            Organization rules are readable by every member, project and team rules by those \
            who can see the project or team, and a member's own rules by that member only.",
        http: HttpBinding::get("/v1/rules/{rule_id}"),
        capability: Capability::Issues,
        effect: Effect::Read,
        exposure: Exposure::ALL,
        example: r#"{"rule_id": "rule_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let viewer = viewer(cx);
        let row = cx
            .tenant()
            .get_rule(input.rule_id.uuid(), input.version, &viewer)
            .await
            .map_err(internal)?
            .ok_or_else(|| match input.version {
                Some(_) => Error::not_found("no rule has this id and version"),
                None => Error::not_found("no rule has this id"),
            })?;
        Rule::from_row(row)
    }
}

/// Which rules to list. Every filter is optional.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RuleListInput {
    /// Only rules or only memory entries.
    pub kind: Option<ContextKind>,
    /// Only rules of this owner type.
    pub owner_type: Option<OwnerType>,
    /// Only the rules of this project.
    pub project_id: Option<ProjectId>,
    /// Only the rules of this team.
    pub team_id: Option<TeamId>,
    /// Only the rules of this member; a member lists only their own.
    pub member_id: Option<MemberId>,
    /// Include archived rules. Defaults to false.
    pub include_archived: Option<bool>,
    /// How many rules to return, 1 to 200. Defaults to 50.
    #[schemars(range(min = 1, max = 200))]
    pub limit: Option<u32>,
    /// The next_cursor of the previous page.
    pub cursor: Option<String>,
}

/// One page of rules, newest first.
#[derive(Debug, Serialize, JsonSchema)]
pub struct RulePage {
    /// The rules on this page, each with its current version.
    pub items: Vec<Rule>,
    /// Pass as cursor to get the next page. Null on the last page.
    pub next_cursor: Option<String>,
}

pub struct RuleList;

impl Operation for RuleList {
    type Input = RuleListInput;
    type Output = RulePage;

    const DEF: OperationDef = OperationDef {
        name: "rule.list",
        summary: "List rules",
        description: "Lists the rules the caller can see with their current versions, newest \
            first, optionally of one kind, owner type, project, team, or member, without the \
            archived ones unless asked. Pages with next_cursor.",
        http: HttpBinding::get("/v1/rules"),
        capability: Capability::Issues,
        effect: Effect::Read,
        exposure: Exposure::ALL,
        example: r#"{"limit": 20}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let limit = limit(input.limit)?;
        let before = input
            .cursor
            .as_deref()
            .map(decode_cursor::<RuleId>)
            .transpose()?;
        let filter = RuleFilter {
            kind: input.kind.map(|kind| kind.as_str().to_owned()),
            owner_type: input.owner_type.map(|owner| owner.as_str().to_owned()),
            project_id: input.project_id.map(ProjectId::uuid),
            team_id: input.team_id.map(TeamId::uuid),
            member_id: input.member_id.map(MemberId::uuid),
            include_archived: input.include_archived.unwrap_or(false),
        };
        let viewer = viewer(cx);
        let mut rows = cx
            .tenant()
            .list_rules(
                &filter,
                &viewer,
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
        Ok(RulePage {
            items: rows
                .into_iter()
                .map(Rule::from_row)
                .collect::<Result<_>>()?,
            next_cursor,
        })
    }
}

fn yes() -> bool {
    true
}

/// A rule to create, or the next version of the rule with this owner and key.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RuleUpsertInput {
    /// Who owns the rule: organization, project, team, or member.
    pub owner_type: OwnerType,
    /// The owning project, with owner_type project.
    pub project_id: Option<ProjectId>,
    /// The owning team, with owner_type team.
    pub team_id: Option<TeamId>,
    /// With owner_type member: the caller, who is the only member that may own their rules.
    pub member_id: Option<MemberId>,
    /// 1 to 60 lowercase letters, digits, and single hyphens, unique per owner.
    pub key: String,
    /// One line of 1 to 200 characters: the rule's line in an index, also when it is demoted.
    pub description: String,
    /// Who gets the rule. A dimension left out matches everything.
    #[serde(default)]
    pub selector: Selector,
    /// always, index, or trigger.
    pub load_mode: LoadMode,
    /// False makes the rule switch off broader rules with its key. Defaults to true.
    #[serde(default = "yes")]
    pub enabled: bool,
    /// The text, at most 32 KiB. Required unless enabled is false.
    #[serde(default)]
    pub body: String,
}

impl RuleUpsertInput {
    fn owner(&self, cx: &Cx) -> Result<Owner> {
        let given = (
            self.project_id.is_some(),
            self.team_id.is_some(),
            self.member_id.is_some(),
        );
        let owner = |project_id, team_id, member_id| Owner {
            owner_type: self.owner_type,
            project_id,
            team_id,
            member_id,
        };
        match (self.owner_type, given) {
            (OwnerType::Organization, (false, false, false)) => Ok(owner(None, None, None)),
            (OwnerType::Project, (true, false, false)) => {
                Ok(owner(self.project_id.map(ProjectId::uuid), None, None))
            }
            (OwnerType::Team, (false, true, false)) => {
                Ok(owner(None, self.team_id.map(TeamId::uuid), None))
            }
            (OwnerType::Member, (false, false, _)) => Ok(owner(
                None,
                None,
                Some(self.member_id.unwrap_or_else(|| member_of(cx)).uuid()),
            )),
            _ => Err(Error::invalid_input(
                "name exactly the owner's identifier: project_id for a project rule, team_id \
                 for a team rule, nothing else for an organization or member rule",
            )),
        }
    }
}

/// One line of 1 to 200 characters: the line of a rule or memory entry in an index.
pub(super) fn check_description(description: &str) -> Result<&str> {
    let description = description.trim();
    if description.is_empty()
        || description.chars().count() > DESCRIPTION_LIMIT_CHARS
        || description.contains('\n')
    {
        return Err(Error::invalid_input(format!(
            "description must be one line of 1 to {DESCRIPTION_LIMIT_CHARS} characters"
        )));
    }
    Ok(description)
}

pub(super) fn unchanged(row: &RuleRow, version: &NewRuleVersion<'_>) -> bool {
    row.archived_at.is_none()
        && row.description == version.description
        && &row.selector == version.selector
        && row.load_mode == version.load_mode
        && row.enabled == version.enabled
        && row.body == version.body
}

pub struct RuleUpsert;

impl Operation for RuleUpsert {
    type Input = RuleUpsertInput;
    type Output = Rule;

    const DEF: OperationDef = OperationDef {
        name: "rule.upsert",
        summary: "Write a rule",
        description: "Creates a rule, or adds the next version of the rule with the same owner \
            and key; an archived rule comes back. Versions are never overwritten, and writing \
            the current content again changes nothing. The selector is checked against the load \
            mode: paths only with trigger, and a trigger needs labels or paths. Organization and \
            project rules are written by owners and admins, a team's by its responsible member \
            and admins, and a member's own rules by that member. A team's call is a proposal \
            (D49): it returns approval_required, and the change is written exactly as proposed \
            once the issue's responsible member approves it; a team never proposes a member's \
            own rules.",
        http: HttpBinding::post("/v1/rules"),
        capability: Capability::Issues,
        effect: Effect::Write,
        exposure: Exposure::ALL,
        example: r#"{"owner_type": "team", "team_id": "team_019ad6a0c3e47b2a9f1d5e8c4b7a6d30", "key": "error-handling", "description": "How errors are typed in the Rust crates", "selector": {"disciplines": ["engineering"]}, "load_mode": "always", "body": "Errors are thiserror enums per crate."}"#,
    };

    async fn authorize(cx: &mut Cx, input: &Self::Input) -> Result<Decision> {
        let owner = input.owner(cx)?;
        may_edit(cx, owner).await
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let owner = input.owner(cx)?;
        let key = check_slug("key", &input.key)?;
        let description = check_description(&input.description)?;
        input
            .selector
            .check(input.load_mode)
            .map_err(|error| Error::invalid_input(format!("selector: {error}")))?;
        if input.enabled && input.body.trim().is_empty() {
            return Err(Error::invalid_input(
                "body is required unless the rule switches broader rules off",
            ));
        }
        if input.body.len() > BODY_LIMIT_BYTES {
            return Err(Error::invalid_input(format!(
                "body must be at most {BODY_LIMIT_BYTES} bytes"
            )));
        }
        let selector = serde_json::to_value(&input.selector).map_err(internal)?;
        let version = NewRuleVersion {
            description,
            selector: &selector,
            load_mode: input.load_mode.as_str(),
            enabled: input.enabled,
            body: &input.body,
            restored_from_version: None,
            author_member_id: member_of(cx).uuid(),
            author_run_id: None,
        };
        let existing = cx
            .tenant()
            .lock_rule_by_key(owner.stored(), RULE, key)
            .await
            .map_err(internal)?;
        let (id, kind) = match existing {
            Some(row) if unchanged(&row, &version) => (row.id, ChangeKind::Updated),
            Some(row) => {
                cx.tenant()
                    .add_rule_version(row.id, &version)
                    .await
                    .map_err(internal)?;
                (row.id, ChangeKind::Updated)
            }
            None => {
                let id = Uuid::now_v7();
                cx.tenant()
                    .insert_rule(id, RULE, owner.stored(), key, &version)
                    .await
                    .map_err(|error| match unique_violation(&error) {
                        Some("context_item_owner_key") => {
                            Error::conflict("a rule with this key was just written; try again")
                        }
                        _ => internal(error),
                    })?;
                (id, ChangeKind::Created)
            }
        };
        let rule = reload(cx, id).await?;
        rule.changed(cx, kind)?;
        Ok(rule)
    }
}

/// Creates a rule owned by a new team, as its template states it, and reports it.
pub(super) async fn create_team_rule(
    cx: &mut Cx,
    team_id: TeamId,
    key: &str,
    version: &NewRuleVersion<'_>,
) -> Result<()> {
    let id = Uuid::now_v7();
    let owner = Owner {
        owner_type: OwnerType::Team,
        project_id: None,
        team_id: Some(team_id.uuid()),
        member_id: None,
    };
    cx.tenant()
        .insert_rule(id, RULE, owner.stored(), key, version)
        .await
        .map_err(internal)?;
    let rule = reload(cx, id).await?;
    rule.changed(cx, ChangeKind::Created)
}

/// The rules a team owns that are not archived, with their current versions, by key.
pub(super) async fn team_rules(cx: &mut Cx, team_id: TeamId) -> Result<Vec<RuleRow>> {
    let filter = RuleFilter {
        kind: Some(RULE.to_owned()),
        owner_type: Some(OwnerType::Team.as_str().to_owned()),
        project_id: None,
        team_id: Some(team_id.uuid()),
        member_id: None,
        include_archived: false,
    };
    let viewer = viewer(cx);
    let mut rows = cx
        .tenant()
        .list_rules(&filter, &viewer, None, 1000)
        .await
        .map_err(internal)?;
    rows.sort_by(|a, b| a.key.cmp(&b.key));
    Ok(rows)
}

/// The rule a team's proposed change would change, as it stands now: the base the approval
/// card shows the stored call against. None for a new rule and for other operations.
pub(crate) async fn rule_base(
    cx: &mut Cx,
    operation: &str,
    input: &Value,
) -> Result<Option<Value>> {
    let id = match operation {
        "rule.upsert" => {
            let input: RuleUpsertInput = serde_json::from_value(input.clone())
                .map_err(|error| Error::invalid_input(error.to_string()))?;
            let owner = input.owner(cx)?;
            cx.tenant()
                .rule_id_by_key(owner.stored(), RULE, input.key.trim())
                .await
                .map_err(internal)?
        }
        "rule.archive" | "rule.rollback" => input
            .get("rule_id")
            .and_then(Value::as_str)
            .and_then(|id| id.parse::<RuleId>().ok())
            .map(RuleId::uuid),
        _ => None,
    };
    let Some(id) = id else {
        return Ok(None);
    };
    let viewer = viewer(cx);
    let row = cx
        .tenant()
        .get_rule(id, None, &viewer)
        .await
        .map_err(internal)?;
    Ok(row.map(|row| json!({ "rule_id": RuleId::from_uuid(row.id), "version": row.version })))
}

/// The rule to archive.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RuleArchiveInput {
    /// The rule's identifier.
    pub rule_id: RuleId,
}

pub struct RuleArchive;

impl Operation for RuleArchive {
    type Input = RuleArchiveInput;
    type Output = Rule;

    const DEF: OperationDef = OperationDef {
        name: "rule.archive",
        summary: "Retire a rule",
        description: "Archives a rule: it reaches no agent from the next compilation, and its \
            versions stay. Writing its key again or rolling it back restores it. Archiving an \
            archived rule changes nothing. Allowed to whoever may edit the rule; a team's call \
            is a proposal that runs once the issue's responsible member approves it.",
        http: HttpBinding::post("/v1/rules/{rule_id}/archive"),
        capability: Capability::Issues,
        effect: Effect::Write,
        exposure: Exposure::ALL,
        example: r#"{"rule_id": "rule_019ad6a0c3e47b2a9f1d5e8c4b7a6d31"}"#,
    };

    async fn authorize(cx: &mut Cx, input: &Self::Input) -> Result<Decision> {
        let row = visible_rule(cx, input.rule_id).await?;
        written_here(&row)?;
        may_edit(cx, Owner::of(&row)?).await
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        cx.tenant()
            .archive_rule(input.rule_id.uuid())
            .await
            .map_err(internal)?;
        let rule = reload(cx, input.rule_id.uuid()).await?;
        rule.changed(cx, ChangeKind::Updated)?;
        Ok(rule)
    }
}

/// The rule to roll back, and the version whose content becomes current again.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RuleRollbackInput {
    /// The rule's identifier.
    pub rule_id: RuleId,
    /// The earlier version to restore.
    pub version: i32,
}

pub struct RuleRollback;

impl Operation for RuleRollback {
    type Input = RuleRollbackInput;
    type Output = Rule;

    const DEF: OperationDef = OperationDef {
        name: "rule.rollback",
        summary: "Roll a rule back",
        description: "Adds a new version with the content of an earlier one (CTX-14); nothing is \
            rewritten, and an archived rule comes back. Allowed to whoever may edit the rule; a \
            team's call is a proposal that runs once the issue's responsible member approves it.",
        http: HttpBinding::post("/v1/rules/{rule_id}/rollback"),
        capability: Capability::Issues,
        effect: Effect::Write,
        exposure: Exposure::ALL,
        example: r#"{"rule_id": "rule_019ad6a0c3e47b2a9f1d5e8c4b7a6d30", "version": 1}"#,
    };

    async fn authorize(cx: &mut Cx, input: &Self::Input) -> Result<Decision> {
        let row = visible_rule(cx, input.rule_id).await?;
        written_here(&row)?;
        may_edit(cx, Owner::of(&row)?).await
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let viewer = viewer(cx);
        cx.tenant()
            .lock_rule(input.rule_id.uuid())
            .await
            .map_err(internal)?
            .ok_or_else(|| Error::not_found("no rule has this id"))?;
        let earlier = cx
            .tenant()
            .get_rule(input.rule_id.uuid(), Some(input.version), &viewer)
            .await
            .map_err(internal)?
            .ok_or_else(|| Error::not_found("the rule has no version with this number"))?;
        cx.tenant()
            .add_rule_version(
                earlier.id,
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
        let rule = reload(cx, earlier.id).await?;
        rule.changed(cx, ChangeKind::Updated)?;
        Ok(rule)
    }
}

/// Whose context to explain.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ContextEffectiveInput {
    /// The team. Required unless issue names an issue assigned to a team.
    pub team_id: Option<TeamId>,
    /// An issue, by id or key such as GRM-12: its labels are matched, and its responsible
    /// member's own rules apply. Without it, the team's responsible member's apply.
    pub issue: Option<String>,
    /// Comma-separated labels to match when no issue is given. Without either, rules addressed
    /// to labels show as not matching.
    pub labels: Option<String>,
    /// Only this agent: `lead` or a roster handle.
    pub agent: Option<String>,
}

/// One agent's effective context.
#[derive(Debug, Serialize, JsonSchema)]
pub struct EffectiveAgent {
    #[serde(flatten)]
    pub explanation: AgentExplanation,
    /// The compiled always text. Null when it holds another member's own rules, which only that
    /// member reads.
    pub always_text: Option<String>,
}

/// What a run of the team would receive now, and why.
#[derive(Debug, Serialize, JsonSchema)]
pub struct EffectiveContext {
    /// The team.
    pub team_id: TeamId,
    /// The issue whose labels were matched, if one was given.
    pub issue_id: Option<IssueId>,
    /// The labels matched. Null: no issue and no labels.
    pub labels: Option<Vec<String>>,
    /// The member whose own rules apply.
    pub responsible_member_id: MemberId,
    /// The content address of the bundle a run would receive now, in hex.
    pub bundle_hash: String,
    /// The lead first, then the roster.
    pub agents: Vec<EffectiveAgent>,
    /// Set when the project's repository is not checked out for this team because it is
    /// outside the addressee of the native instruction files: why, in a sentence.
    pub without_checkout: Option<String>,
    /// Each repository of the project whose rules were read: the commit they come from and
    /// the files that failed validation.
    pub repository_rules: Vec<RepositoryRules>,
}

/// Where a repository's rules come from (section 20.3).
#[derive(Debug, Serialize, JsonSchema)]
pub struct RepositoryRules {
    /// The repository, as owner/name.
    pub repository: String,
    /// The default branch, as GitHub named it when the rules were read.
    pub branch: Option<String>,
    /// The commit the rules were read at. Null when there was nothing to read: the
    /// repository's rules are archived, and note says why.
    pub commit: Option<String>,
    /// Why no rules were read.
    pub note: Option<String>,
    /// When the default branch's head was read.
    pub synced_at: Timestamp,
    /// The rule files that were not read, each with the reason.
    pub rejected: Vec<RejectedRuleFile>,
}

/// A rule file that failed validation.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
pub struct RejectedRuleFile {
    /// The file's path in the repository.
    pub path: String,
    /// Why it was not read.
    pub reason: String,
}

pub struct ContextEffective;

impl Operation for ContextEffective {
    type Input = ContextEffectiveInput;
    type Output = EffectiveContext;

    const DEF: OperationDef = OperationDef {
        name: "context.effective",
        summary: "Explain a team's context",
        description: "Compiles, without starting a run, the context a team's lead and each \
            roster entry would receive: every rule that applies in delivery order with its owner, \
            source, version, selector, load mode, size, and whether it replaced a broader rule \
            or was demoted to the index because the always text was over its limit; and every \
            rule that does not apply with the reason. The same compiler builds a run's bundle. \
            Readable by whoever can see the team.",
        http: HttpBinding::get("/v1/context/effective"),
        capability: Capability::Issues,
        effect: Effect::Read,
        exposure: Exposure::ALL,
        example: r#"{"team_id": "team_019ad6a0c3e47b2a9f1d5e8c4b7a6d30", "labels": "bug"}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        if input.issue.is_some() && input.labels.is_some() {
            return Err(Error::invalid_input(
                "give an issue or labels, not both: an issue brings its own labels",
            ));
        }
        let issue = match input.issue.as_deref() {
            Some(reference) => Some(find_row(cx, reference).await?),
            None => None,
        };
        let team_id = input
            .team_id
            .or_else(|| issue.as_ref()?.assignee_team_id.map(TeamId::from_uuid))
            .ok_or_else(|| {
                Error::invalid_input("team_id is required unless the issue is assigned to a team")
            })?;
        let sight = &sight(cx);
        let team = cx
            .tenant()
            .get_team(team_id.uuid(), sight)
            .await
            .map_err(internal)?
            .ok_or_else(|| Error::not_found("no team has this id"))?;
        let responsible = issue.as_ref().map_or(team.responsible_member_id, |issue| {
            issue.responsible_member_id
        });
        let labels = match (&issue, input.labels.as_deref()) {
            (Some(issue), _) => Some(issue.labels.clone()),
            (None, Some(text)) => Some(
                text.split(',')
                    .map(str::trim)
                    .filter(|label| !label.is_empty())
                    .map(str::to_owned)
                    .collect(),
            ),
            (None, None) => None,
        };
        let TeamContext {
            compilation,
            without_checkout,
        } = compile_team(cx.tenant(), &team, sight, responsible, labels.clone()).await?;
        let repositories = cx
            .tenant()
            .list_project_repositories(&[team.project_id])
            .await
            .map_err(internal)?;
        let repository_rules = cx
            .tenant()
            .repository_rule_syncs(team.project_id)
            .await
            .map_err(internal)?
            .into_iter()
            .map(|sync| RepositoryRules {
                repository: repositories
                    .iter()
                    .find(|r| r.id == sync.project_repository_id)
                    .map_or_else(String::new, |r| repository_name(&r.remote_url)),
                branch: sync.branch,
                commit: sync.commit,
                note: sync.note,
                synced_at: sync.synced_at.into(),
                rejected: serde_json::from_value(sync.rejected).unwrap_or_default(),
            })
            .collect();
        let withheld = responsible != member_of(cx).uuid();
        let hash = compilation.bundle.hash();
        let agents: Vec<EffectiveAgent> = compilation
            .agents
            .into_iter()
            .zip(compilation.bundle.agents)
            .filter(|(explanation, _)| {
                input
                    .agent
                    .as_deref()
                    .is_none_or(|handle| explanation.handle == handle)
            })
            .map(|(explanation, bundle)| {
                let private = withheld
                    && explanation.applied.iter().any(|applied| {
                        applied.rule.owner == OwnerType::Member
                            && applied.delivered_as == LoadMode::Always
                    });
                EffectiveAgent {
                    always_text: (!private).then_some(bundle.always_text),
                    explanation,
                }
            })
            .collect();
        if agents.is_empty() {
            return Err(Error::not_found("the team has no agent with this handle"));
        }
        Ok(EffectiveContext {
            team_id,
            issue_id: issue.map(|issue| IssueId::from_uuid(issue.id)),
            labels,
            responsible_member_id: MemberId::from_uuid(responsible),
            bundle_hash: hash.iter().map(|byte| format!("{byte:02x}")).collect(),
            agents,
            without_checkout,
            repository_rules,
        })
    }
}
