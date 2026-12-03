use std::collections::BTreeMap;

use gremlet_core::id::{AgentId, ProjectRepositoryId, TeamId};
use gremlet_core::model::{AgentKind, Harness, RepoAccess};
use gremlet_core::timestamp::Timestamp;
use gremlet_core::{Error, Result};
use gremlet_db::{AgentChanges, AgentRow, NewAgent, unique_violation};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::structure::{check_slug, managers_only, optional, patch, required, sight, slugify};
use super::team::{RepositoryAccess, Team, load_team, record_revision, repository_access};
use crate::operation::{
    Audience, Capability, Change, ChangeKind, Cx, Decision, Effect, Exposure, HttpBinding,
    Operation, OperationDef,
};
use crate::platform::internal;

const NAME_MAX_CHARS: usize = 200;
const ROLE_MAX_CHARS: usize = 2000;
const INSTRUCTIONS_MAX_CHARS: usize = 50_000;
const MAX_TOOLS: usize = 200;

/// A lead or a subagent: one entry of a team's roster.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Agent {
    /// The agent's identifier.
    pub id: AgentId,
    /// The team the agent belongs to.
    pub team_id: TeamId,
    /// `lead` for the team's main agent, `subagent` for a member of its roster.
    pub kind: AgentKind,
    /// The display name.
    pub name: String,
    /// The agent's name in the harness and in mentions, unique in the team.
    pub handle: String,
    /// Seeds the agent's gremlin avatar.
    pub avatar_seed: String,
    /// What the agent is for, in a sentence or two. The lead reads it to decide whom to call.
    pub role_description: String,
    /// Instructions for this agent only. Markdown.
    pub instructions: String,
    /// The model. Null: the harness's own default.
    pub model: Option<String>,
    /// The reasoning effort. Null: the harness's own default.
    pub effort: Option<String>,
    /// The tools the agent may use. Null: the defaults of the team's harness.
    pub tools: Option<Vec<String>>,
    /// The agent's access to the project's repositories. Null: the team's. It can only narrow it.
    pub repo_access: Option<RepoAccess>,
    /// The agent's own level for each repository it narrows, over its effective access (TEAM-20):
    /// a repository absent here takes the level it already holds.
    pub repositories: BTreeMap<ProjectRepositoryId, RepoAccess>,
    /// The agent's place in the roster: the lead first, then by position.
    pub position: i32,
    /// When the agent was added.
    pub created_at: Timestamp,
    /// When the agent last changed.
    pub updated_at: Timestamp,
    /// When the agent was archived. Null while it is active.
    pub archived_at: Option<Timestamp>,
}

impl Agent {
    pub(super) fn from_row(row: AgentRow) -> Result<Self> {
        Ok(Self {
            id: AgentId::from_uuid(row.id),
            team_id: TeamId::from_uuid(row.team_id),
            kind: row.kind.parse().map_err(internal)?,
            name: row.name,
            handle: row.handle,
            avatar_seed: row.avatar_seed,
            role_description: row.role_description,
            instructions: row.instructions,
            model: row.model,
            effort: row.effort,
            tools: row.tools,
            repo_access: row
                .repo_access
                .map(|access| access.parse())
                .transpose()
                .map_err(internal)?,
            repositories: super::team::repositories_of(&row.repositories)?,
            position: row.position,
            created_at: row.created_at.into(),
            updated_at: row.updated_at.into(),
            archived_at: row.archived_at.map(Into::into),
        })
    }

    fn changed(&self, cx: &mut Cx, kind: ChangeKind) -> Result<()> {
        cx.changed(Change::new(
            "agent",
            self.id.uuid(),
            kind,
            format!("{} {}", self.id, self.handle),
            self,
            Audience::team(self.team_id),
        )?);
        Ok(())
    }
}

fn rank(access: RepoAccess) -> u8 {
    match access {
        RepoAccess::None => 0,
        RepoAccess::Read => 1,
        RepoAccess::Write => 2,
    }
}

pub(super) fn effort(value: &str) -> Result<&str> {
    required("effort", value, 32)
}

pub(super) fn tools(value: &[String]) -> Result<()> {
    if value.len() > MAX_TOOLS
        || value
            .iter()
            .any(|tool| tool.trim().is_empty() || tool.chars().count() > 200)
    {
        return Err(Error::invalid_input(format!(
            "tools: at most {MAX_TOOLS} names of 1 to 200 characters"
        )));
    }
    Ok(())
}

fn handle_conflict(error: gremlet_db::Error) -> Error {
    match unique_violation(&error) {
        Some("agent_team_id_handle_key") => {
            Error::conflict("an agent of this team already has this handle")
        }
        Some("agent_team_lead_key") => Error::conflict("the team already has a lead"),
        _ => internal(error),
    }
}

/// The fields of a new agent, for a lead and for a subagent alike.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AgentSpec {
    /// The display name, 1 to 200 characters.
    pub name: String,
    /// The agent's name in the harness and in mentions: lowercase letters, digits, and hyphens.
    /// Defaults to one made from the name (`lead` for a lead). Unique in the team.
    pub handle: Option<String>,
    /// What the agent is for, in a sentence or two.
    pub role_description: Option<String>,
    /// Instructions for this agent only. Markdown.
    pub instructions: Option<String>,
    /// The model. Defaults to the harness's own.
    pub model: Option<String>,
    /// The reasoning effort. Defaults to the harness's own.
    pub effort: Option<String>,
    /// The tools the agent may use. Defaults to those of the team's harness.
    pub tools: Option<Vec<String>>,
    /// The agent's access to the repositories. Defaults to the team's. It can only narrow it.
    pub repo_access: Option<RepoAccess>,
    /// The agent's own level for each of its team's project's repositories, over `repo_access`
    /// (TEAM-20): never above its team's for that repository.
    pub repositories: Option<Vec<RepositoryAccess>>,
    /// Seeds the gremlin avatar. Defaults to a random one.
    pub avatar_seed: Option<String>,
}

/// An agent's specification, checked: its handle, and the texts and settings as stored.
pub(super) struct CheckedSpec<'a> {
    pub(super) name: &'a str,
    pub(super) handle: String,
    role_description: &'a str,
    instructions: &'a str,
    model: Option<&'a str>,
    effort: Option<&'a str>,
}

/// Checks an agent's specification without touching the database, as a template version is
/// checked when it is published.
pub(super) fn check_spec(
    spec: &AgentSpec,
    harness: Harness,
    team_access: RepoAccess,
    kind: AgentKind,
) -> Result<CheckedSpec<'_>> {
    let name = required("name", &spec.name, NAME_MAX_CHARS)?;
    let handle = match spec.handle.as_deref() {
        Some(handle) => check_slug("handle", handle)?.to_owned(),
        None if kind == AgentKind::Lead => "lead".to_owned(),
        None => slugify(name),
    };
    check_slug("handle", &handle).map_err(|_| {
        Error::invalid_input("name has no letters or digits to make a handle from; pass handle")
    })?;
    let role_description = optional(
        "role_description",
        spec.role_description.as_deref(),
        ROLE_MAX_CHARS,
    )?;
    let instructions = optional(
        "instructions",
        spec.instructions.as_deref(),
        INSTRUCTIONS_MAX_CHARS,
    )?;
    let model = match spec.model.as_deref() {
        Some(value) => {
            let value = required("model", value, 200)?;
            crate::models::judge(harness, value)?;
            Some(value)
        }
        None => None,
    };
    let effort = spec.effort.as_deref().map(effort).transpose()?;
    if let Some(list) = &spec.tools {
        tools(list)?;
    }
    if spec
        .repo_access
        .is_some_and(|access| rank(access) > rank(team_access))
    {
        return Err(Error::invalid_input(
            "repo_access can only narrow the team's access",
        ));
    }
    Ok(CheckedSpec {
        name,
        handle,
        role_description,
        instructions,
        model,
        effort,
    })
}

/// Inserts an agent of a team and reports it. The caller records the team's revision.
pub(super) async fn insert_agent(
    cx: &mut Cx,
    team: &Team,
    kind: AgentKind,
    spec: &AgentSpec,
) -> Result<Agent> {
    let CheckedSpec {
        name,
        handle,
        role_description,
        instructions,
        model,
        effort,
    } = check_spec(spec, team.harness, team.repo_access, kind)?;
    let access = repository_access(
        cx,
        team.project_id,
        spec.repositories.as_deref().unwrap_or_default(),
        Some(team),
    )
    .await?;
    if let Some(model) = model {
        crate::models::checked(cx.tenant(), team.harness, model).await?;
    }
    let pairs: Vec<(uuid::Uuid, &str)> = access
        .iter()
        .map(|(repository_id, level)| (*repository_id, level.as_str()))
        .collect();
    let id = AgentId::new();
    let avatar_seed = match spec.avatar_seed.as_deref() {
        Some(seed) => required("avatar_seed", seed, 64)?.to_owned(),
        None => id.uuid().simple().to_string()[20..].to_owned(),
    };
    cx.tenant()
        .insert_agent(&NewAgent {
            id: id.uuid(),
            team_id: team.id.uuid(),
            kind: kind.as_str(),
            name,
            handle: &handle,
            avatar_seed: &avatar_seed,
            role_description,
            instructions,
            model,
            effort,
            tools: spec.tools.as_deref(),
            repo_access: spec.repo_access.map(RepoAccess::as_str),
        })
        .await
        .map_err(handle_conflict)?;
    if !access.is_empty() {
        cx.tenant()
            .set_agent_repository_access(id.uuid(), team.id.uuid(), team.project_id.uuid(), &pairs)
            .await
            .map_err(internal)?;
    }
    let agent = load_agent(cx, id).await?;
    agent.changed(cx, ChangeKind::Created)?;
    Ok(agent)
}

async fn load_agent(cx: &mut Cx, id: AgentId) -> Result<Agent> {
    let sight = &sight(cx);
    let row = cx
        .tenant()
        .get_agent(id.uuid(), sight)
        .await
        .map_err(internal)?
        .ok_or_else(|| Error::not_found("no agent has this id"))?;
    Agent::from_row(row)
}

/// A new subagent.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AgentAddInput {
    /// The team's identifier.
    pub team_id: TeamId,
    /// The display name, 1 to 200 characters.
    pub name: String,
    /// The agent's name in the harness and in mentions: lowercase letters, digits, and hyphens.
    /// Defaults to one made from the name. Unique in the team.
    pub handle: Option<String>,
    /// What the agent is for, in a sentence or two.
    pub role_description: Option<String>,
    /// Instructions for this agent only. Markdown.
    pub instructions: Option<String>,
    /// The model. Defaults to the harness's own.
    pub model: Option<String>,
    /// The reasoning effort. Defaults to the harness's own.
    pub effort: Option<String>,
    /// The tools the agent may use. Defaults to those of the team's harness.
    pub tools: Option<Vec<String>>,
    /// The agent's access to the repositories. Defaults to the team's. It can only narrow it.
    pub repo_access: Option<RepoAccess>,
    /// The agent's own level for each of its team's project's repositories, over `repo_access`
    /// (TEAM-20): never above its team's for that repository.
    pub repositories: Option<Vec<RepositoryAccess>>,
    /// Seeds the gremlin avatar. Defaults to a random one.
    pub avatar_seed: Option<String>,
}

pub struct AgentAdd;

impl Operation for AgentAdd {
    type Input = AgentAddInput;
    type Output = Agent;

    const DEF: OperationDef = OperationDef {
        name: "agent.add",
        summary: "Add a subagent to a team",
        description: "Adds a subagent to a team's roster and returns it. The roster is translated \
            into the harness's own subagent definitions at the team's next run. A team has one lead, \
            created with the team. The team's configuration revision rises. Owners, admins, and teams granted teams.manage.",
        http: HttpBinding::post("/v1/teams/{team_id}/agents").created(),
        capability: Capability::Teams,
        effect: Effect::Write,
        exposure: Exposure::ALL,
        example: r#"{"team_id": "team_019ad6a0c3e47b2a9f1d5e8c4b7a6d30", "name": "Reviewer", "role_description": "Reviews diffs for correctness.", "model": "claude-sonnet-5-5", "effort": "medium", "tools": ["read", "grep"]}"#,
    };

    async fn authorize(cx: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(managers_only(cx, Self::DEF.capability, "edit rosters"))
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let team = load_team(cx, input.team_id).await?;
        if team.archived_at.is_some() {
            return Err(Error::conflict("the team is archived"));
        }
        let spec = AgentSpec {
            name: input.name,
            handle: input.handle,
            role_description: input.role_description,
            instructions: input.instructions,
            model: input.model,
            effort: input.effort,
            tools: input.tools,
            repo_access: input.repo_access,
            repositories: input.repositories,
            avatar_seed: input.avatar_seed,
        };
        let agent = insert_agent(cx, &team, AgentKind::Subagent, &spec).await?;
        record_revision(cx, input.team_id).await?;
        Ok(agent)
    }
}

/// The agent to read.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AgentGetInput {
    /// The agent's identifier.
    pub agent_id: AgentId,
}

pub struct AgentGet;

impl Operation for AgentGet {
    type Input = AgentGetInput;
    type Output = Agent;

    const DEF: OperationDef = OperationDef {
        name: "agent.get",
        summary: "Get an agent",
        description: "Returns one agent of a team the caller can see.",
        http: HttpBinding::get("/v1/agents/{agent_id}"),
        capability: Capability::Issues,
        effect: Effect::Read,
        exposure: Exposure::ALL,
        example: r#"{"agent_id": "agt_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        load_agent(cx, input.agent_id).await
    }
}

/// The team whose roster to list.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AgentListInput {
    /// The team's identifier.
    pub team_id: TeamId,
    /// Include archived agents. Defaults to false.
    pub include_archived: Option<bool>,
}

/// A team's roster.
#[derive(Debug, Serialize, JsonSchema)]
pub struct AgentPage {
    /// The agents: the lead first, then by position.
    pub items: Vec<Agent>,
}

pub struct AgentList;

impl Operation for AgentList {
    type Input = AgentListInput;
    type Output = AgentPage;

    const DEF: OperationDef = OperationDef {
        name: "agent.list",
        summary: "List a team's roster",
        description: "Lists the agents of a team: the lead first, then the subagents by position.",
        http: HttpBinding::get("/v1/teams/{team_id}/agents"),
        capability: Capability::Issues,
        effect: Effect::Read,
        exposure: Exposure::ALL,
        example: r#"{"team_id": "team_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        load_team(cx, input.team_id).await?;
        let rows = cx
            .tenant()
            .list_agents(
                &[input.team_id.uuid()],
                input.include_archived.unwrap_or(false),
            )
            .await
            .map_err(internal)?;
        Ok(AgentPage {
            items: rows
                .into_iter()
                .map(Agent::from_row)
                .collect::<Result<_>>()?,
        })
    }
}

/// Changes to an agent. Fields left out stay as they are.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AgentUpdateInput {
    /// The agent's identifier.
    pub agent_id: AgentId,
    /// The display name.
    pub name: Option<String>,
    /// What the agent is for.
    pub role_description: Option<String>,
    /// Instructions for this agent only. Markdown.
    pub instructions: Option<String>,
    /// The model. Null: the harness's own default.
    #[serde(
        default,
        deserialize_with = "patch",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(with = "Option<String>")]
    pub model: Option<Option<String>>,
    /// The reasoning effort. Null: the harness's own default.
    #[serde(
        default,
        deserialize_with = "patch",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(with = "Option<String>")]
    pub effort: Option<Option<String>>,
    /// The tools the agent may use. Null: the harness's defaults; an empty list: none.
    #[serde(
        default,
        deserialize_with = "patch",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(with = "Option<Vec<String>>")]
    pub tools: Option<Option<Vec<String>>>,
    /// The agent's repository access. Null: the team's. It can only narrow it.
    #[serde(
        default,
        deserialize_with = "patch",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(with = "Option<RepoAccess>")]
    pub repo_access: Option<Option<RepoAccess>>,
    /// The agent's own level for each repository of its team's project, over its effective access
    /// (TEAM-20): never above its team's for that repository. Replaces the rows it has; empty
    /// clears them.
    pub repositories: Option<Vec<RepositoryAccess>>,
    /// The place in the roster, 0 or more.
    #[schemars(range(min = 0))]
    pub position: Option<i32>,
}

pub struct AgentUpdate;

impl Operation for AgentUpdate {
    type Input = AgentUpdateInput;
    type Output = Agent;

    const DEF: OperationDef = OperationDef {
        name: "agent.update",
        summary: "Edit an agent",
        description: "Changes an agent's name, role, instructions, model, effort, tools, repository \
            access, or position and returns it. Fields left out stay as they are; null clears model, \
            effort, tools, or repo_access back to the default. The handle never changes. The team's \
            configuration revision rises, and the change takes effect at the team's next run. Owners, \
            admins, and teams granted teams.manage.",
        http: HttpBinding::post("/v1/agents/{agent_id}/update"),
        capability: Capability::Teams,
        effect: Effect::Write,
        exposure: Exposure::ALL,
        example: r#"{"agent_id": "agt_019ad6a0c3e47b2a9f1d5e8c4b7a6d30", "model": "claude-opus-5-5", "effort": "high"}"#,
    };

    async fn authorize(cx: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(managers_only(cx, Self::DEF.capability, "edit rosters"))
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let current = load_agent(cx, input.agent_id).await?;
        if current.archived_at.is_some() {
            return Err(Error::conflict("the agent is archived"));
        }
        let team = load_team(cx, current.team_id).await?;
        let name = input
            .name
            .as_deref()
            .map(|name| required("name", name, NAME_MAX_CHARS))
            .transpose()?;
        let role_description = input
            .role_description
            .as_deref()
            .map(|text| optional("role_description", Some(text), ROLE_MAX_CHARS))
            .transpose()?;
        let instructions = input
            .instructions
            .as_deref()
            .map(|text| optional("instructions", Some(text), INSTRUCTIONS_MAX_CHARS))
            .transpose()?;
        let model_change = match &input.model {
            Some(Some(value)) => Some(Some(
                crate::models::checked(cx.tenant(), team.harness, value).await?,
            )),
            Some(None) => Some(None),
            None => None,
        };
        let effort_change = match &input.effort {
            Some(Some(value)) => Some(Some(effort(value)?)),
            Some(None) => Some(None),
            None => None,
        };
        let tools_change = match &input.tools {
            Some(Some(list)) => {
                tools(list)?;
                Some(Some(list.as_slice()))
            }
            Some(None) => Some(None),
            None => None,
        };
        if let Some(Some(access)) = input.repo_access
            && rank(access) > rank(team.repo_access)
        {
            return Err(Error::invalid_input(
                "repo_access can only narrow the team's access",
            ));
        }
        let access = match input.repositories.as_deref() {
            Some(list) => Some(repository_access(cx, team.project_id, list, Some(&team)).await?),
            None => None,
        };
        cx.tenant()
            .update_agent(
                input.agent_id.uuid(),
                &AgentChanges {
                    name,
                    role_description,
                    instructions,
                    model: model_change.as_ref().map(|model| model.as_deref()),
                    effort: effort_change,
                    tools: tools_change,
                    repo_access: input
                        .repo_access
                        .map(|access| access.map(RepoAccess::as_str)),
                    position: input.position,
                },
            )
            .await
            .map_err(internal)?
            .ok_or_else(|| Error::not_found("no agent has this id"))?;
        if let Some(access) = access {
            let pairs: Vec<(uuid::Uuid, &str)> = access
                .iter()
                .map(|(repository_id, level)| (*repository_id, level.as_str()))
                .collect();
            cx.tenant()
                .set_agent_repository_access(
                    input.agent_id.uuid(),
                    current.team_id.uuid(),
                    team.project_id.uuid(),
                    &pairs,
                )
                .await
                .map_err(internal)?;
        }
        let agent = load_agent(cx, input.agent_id).await?;
        agent.changed(cx, ChangeKind::Updated)?;
        record_revision(cx, current.team_id).await?;
        Ok(agent)
    }
}

/// The agent to archive.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AgentArchiveInput {
    /// The agent's identifier.
    pub agent_id: AgentId,
}

pub struct AgentArchive;

impl Operation for AgentArchive {
    type Input = AgentArchiveInput;
    type Output = Agent;

    const DEF: OperationDef = OperationDef {
        name: "agent.archive",
        summary: "Remove a subagent from a team",
        description: "Archives a subagent: it leaves the roster at the team's next run and its \
            history stays. The lead cannot be archived; archive the team instead. Archiving an \
            archived agent changes nothing. Owners, admins, and teams granted teams.manage.",
        http: HttpBinding::post("/v1/agents/{agent_id}/archive"),
        capability: Capability::Teams,
        effect: Effect::Write,
        exposure: Exposure::ALL,
        example: r#"{"agent_id": "agt_019ad6a0c3e47b2a9f1d5e8c4b7a6d31"}"#,
    };

    async fn authorize(cx: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(managers_only(cx, Self::DEF.capability, "edit rosters"))
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let current = load_agent(cx, input.agent_id).await?;
        if current.kind == AgentKind::Lead {
            return Err(Error::conflict(
                "a team's lead cannot be archived; archive the team",
            ));
        }
        let row = cx
            .tenant()
            .archive_agent(input.agent_id.uuid())
            .await
            .map_err(internal)?
            .ok_or_else(|| Error::not_found("no agent has this id"))?;
        let agent = Agent::from_row(row)?;
        agent.changed(cx, ChangeKind::Updated)?;
        record_revision(cx, current.team_id).await?;
        Ok(agent)
    }
}

pub(super) fn member_of(cx: &Cx) -> gremlet_core::id::MemberId {
    cx.principal().member_id()
}
