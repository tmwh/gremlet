use std::collections::BTreeMap;

use gremlet_core::id::{MemberId, ProjectId, ProjectRepositoryId, TeamId, WorkerId};
use gremlet_core::model::{AgentKind, Harness, RepoAccess, TeamOrigin, Visibility};
use gremlet_core::timestamp::Timestamp;
use gremlet_core::{Error, Result};
use gremlet_db::{
    NewTeam, TeamChanges, TeamFilter, TeamRow, team_tree_violation, unique_violation,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::agent::{Agent, AgentSpec, insert_agent, member_of};
use super::issue::issue_view;
use super::project::load_project;
use super::structure::{
    check_slug, decode_cursor, encode_cursor, managers_only, optional, patch, required, settings,
    sight, slugify, team_places, team_sets_visibility,
};
use super::worker::{limit, pool};
use crate::guards;
use crate::operation::{
    Audience, Capability, Change, ChangeKind, Cx, Decision, Effect, Exposure, HttpBinding,
    Operation, OperationDef,
};
use crate::orchestration::release_outlived_pauses;
use crate::platform::internal;

pub(super) const NAME_MAX_CHARS: usize = 200;
pub(super) const PURPOSE_MAX_CHARS: usize = 2000;
pub(super) const INSTRUCTIONS_MAX_CHARS: usize = 50_000;
/// The range of a team's compaction threshold, in tokens (D69). The floor stays above every
/// harness's own fixed context (about 18,600 tokens on Codex), below which the harness compacts
/// before every request.
const COMPACTION_THRESHOLD_TOKENS: std::ops::RangeInclusive<u64> = 30_000..=10_000_000;
const MAX_DISCIPLINES: usize = 20;

/// The capability groups a team can be granted beyond the defaults every team has (section 9.2).
const GRANTABLE: &[&str] = &[
    "pull_requests",
    "projects.manage",
    "teams.manage",
    "staffing",
    "budgets.manage",
    "workers.read",
    "usage.read",
    "routines.manage",
    "plugins.propose",
];

/// A capability group granted to a team.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TeamGrant {
    /// The capability group, such as `staffing` or `pull_requests`.
    pub capability: String,
    /// Always empty: a grant is limited by its capability group alone, so a
    /// scope narrows nothing and is refused on write. A scope stored before
    /// that rule is shown back so an admin can clear it.
    #[serde(default)]
    pub scope: String,
}

/// The template version a team was instantiated from.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct TeamTemplate {
    /// The template's slug.
    pub template: String,
    /// The version it was instantiated from. A later version does not reach the team.
    pub version: u32,
    /// The child entry of its parent's template the team fills. Null for the root of an
    /// instantiation.
    pub child_key: Option<String>,
}

/// A team: a lead and a roster on one harness, in one project.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Team {
    /// The team's identifier.
    pub id: TeamId,
    /// The project the team lives in. It never changes.
    pub project_id: ProjectId,
    /// The team's name outside its project: the project's key, a slash, and the team's slug.
    pub key: String,
    /// The team it reports to, in any project. Null for a team at the top.
    pub parent_team_id: Option<TeamId>,
    /// The member a team at the top reports to. Null for a team that reports to a team.
    pub reports_to_member_id: Option<MemberId>,
    /// The display name.
    pub name: String,
    /// The team's handle, unique in its project.
    pub slug: String,
    /// What the team is for.
    pub purpose: String,
    /// The harness every agent of the team runs on.
    pub harness: Harness,
    /// Pins the harness version. Null: the version the worker has.
    pub harness_version_pin: Option<String>,
    /// The disciplines the team works in, such as `engineering`; rules are addressed to them.
    pub disciplines: Vec<String>,
    /// Instructions for the whole team. Markdown.
    pub instructions: String,
    /// What the team may do to the project's repositories.
    pub repo_access: RepoAccess,
    /// The team's own level for each repository it sets one on, over `repo_access` (TEAM-20): a
    /// repository absent here takes the team's level.
    pub repositories: BTreeMap<ProjectRepositoryId, RepoAccess>,
    /// Whether the team is a standing part of the company or was hired on demand.
    pub origin: TeamOrigin,
    /// The worker the team runs on. Null: the pool decides.
    pub target_worker_id: Option<WorkerId>,
    /// The pool the team runs on. Null: the project's default pool.
    pub target_pool: Option<String>,
    /// The member whose accounts pay for the team's runs.
    pub responsible_member_id: MemberId,
    /// Who can see the team.
    pub visibility: Visibility,
    /// Settings, a JSON object.
    pub settings: Value,
    /// Rises with every change to the team, its roster, or its grants. A run records the one it used.
    pub config_revision: i64,
    /// The capability groups granted to the team.
    pub grants: Vec<TeamGrant>,
    /// The roster that is not archived: the lead first, then the subagents by position.
    pub agents: Vec<Agent>,
    /// The template version the team was instantiated from. Null for a team made from scratch.
    pub template: Option<TeamTemplate>,
    /// When the team was created.
    pub created_at: Timestamp,
    /// When the team last changed.
    pub updated_at: Timestamp,
    /// When an on-demand team was dismissed.
    pub dismissed_at: Option<Timestamp>,
    /// When the team was archived. Null while it is active.
    pub archived_at: Option<Timestamp>,
}

/// The team's compaction threshold from its settings, `compaction.threshold_tokens` (D69).
/// None: the harness compacts when it decides to.
pub(crate) fn compaction_threshold_tokens(settings: &Value) -> Option<u32> {
    settings["compaction"]["threshold_tokens"]
        .as_u64()
        .and_then(|tokens| u32::try_from(tokens).ok())
}

/// Refuses a compaction setting the team's harness cannot honour or that is out of range.
fn check_compaction(harness: Harness, settings: &Value) -> Result<()> {
    let Some(compaction) = settings.get("compaction") else {
        return Ok(());
    };
    let shape = || {
        Error::invalid_input(format!(
            "settings.compaction must be an object with threshold_tokens, a number of tokens from {} to {}, or null",
            COMPACTION_THRESHOLD_TOKENS.start(),
            COMPACTION_THRESHOLD_TOKENS.end()
        ))
    };
    let Some(fields) = compaction.as_object() else {
        return Err(shape());
    };
    if fields.keys().any(|key| key != "threshold_tokens") {
        return Err(shape());
    }
    match fields.get("threshold_tokens") {
        None | Some(Value::Null) => Ok(()),
        Some(tokens)
            if tokens
                .as_u64()
                .is_some_and(|t| t < *COMPACTION_THRESHOLD_TOKENS.start()) =>
        {
            Err(Error::invalid_input(format!(
                "settings.compaction.threshold_tokens must be at least {}: below a harness's own fixed context a team would compact before every request",
                COMPACTION_THRESHOLD_TOKENS.start()
            )))
        }
        Some(tokens)
            if !tokens
                .as_u64()
                .is_some_and(|t| COMPACTION_THRESHOLD_TOKENS.contains(&t)) =>
        {
            Err(shape())
        }
        Some(_) if !harness.compaction_threshold() => Err(Error::invalid_input(format!(
            "{} has no compaction threshold a team can set",
            harness.as_str()
        ))),
        Some(_) => Ok(()),
    }
}

impl Team {
    fn from_parts(row: TeamRow, grants: Vec<TeamGrant>, agents: Vec<Agent>) -> Result<Self> {
        Ok(Self {
            id: TeamId::from_uuid(row.id),
            project_id: ProjectId::from_uuid(row.project_id),
            key: format!("{}/{}", row.project_key, row.slug),
            parent_team_id: row.parent_team_id.map(TeamId::from_uuid),
            reports_to_member_id: row.reports_to_member_id.map(MemberId::from_uuid),
            name: row.name,
            slug: row.slug,
            purpose: row.purpose,
            harness: row.harness.parse().map_err(internal)?,
            harness_version_pin: row.harness_version_pin,
            disciplines: row.disciplines,
            instructions: row.instructions,
            repo_access: row.repo_access.parse().map_err(internal)?,
            repositories: repositories_of(&row.repositories)?,
            origin: row.origin.parse().map_err(internal)?,
            target_worker_id: row.target_worker_id.map(WorkerId::from_uuid),
            target_pool: row.target_pool,
            responsible_member_id: MemberId::from_uuid(row.responsible_member_id),
            visibility: row.visibility.parse().map_err(internal)?,
            settings: row.settings,
            config_revision: row.config_revision,
            grants,
            agents,
            template: match (row.template_slug, row.template_version) {
                (Some(template), Some(version)) => Some(TeamTemplate {
                    template,
                    version: u32::try_from(version).map_err(internal)?,
                    child_key: row.template_child_key,
                }),
                _ => None,
            },
            created_at: row.created_at.into(),
            updated_at: row.updated_at.into(),
            dismissed_at: row.dismissed_at.map(Into::into),
            archived_at: row.archived_at.map(Into::into),
        })
    }

    fn changed(&self, cx: &mut Cx, kind: ChangeKind) -> Result<()> {
        cx.changed(Change::new(
            "team",
            self.id.uuid(),
            kind,
            format!("{} {}", self.key, self.name),
            self,
            Audience::team(self.id),
        )?);
        Ok(())
    }
}

async fn hydrate(cx: &mut Cx, rows: Vec<TeamRow>) -> Result<Vec<Team>> {
    let ids: Vec<_> = rows.iter().map(|row| row.id).collect();
    let mut grants: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for grant in cx.tenant().team_grants(&ids).await.map_err(internal)? {
        grants.entry(grant.team_id).or_default().push(TeamGrant {
            capability: grant.capability,
            scope: grant.scope,
        });
    }
    let mut agents: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for agent in cx
        .tenant()
        .list_agents(&ids, false)
        .await
        .map_err(internal)?
    {
        agents
            .entry(agent.team_id)
            .or_default()
            .push(Agent::from_row(agent)?);
    }
    rows.into_iter()
        .map(|row| {
            let grants = grants.remove(&row.id).unwrap_or_default();
            let agents = agents.remove(&row.id).unwrap_or_default();
            Team::from_parts(row, grants, agents)
        })
        .collect()
}

/// Loads a team the caller may see, with its grants and roster.
pub(super) async fn load_team(cx: &mut Cx, id: TeamId) -> Result<Team> {
    let sight = &sight(cx);
    let row = cx
        .tenant()
        .get_team(id.uuid(), sight)
        .await
        .map_err(internal)?
        .ok_or_else(|| Error::not_found("no team has this id"))?;
    Ok(hydrate(cx, vec![row]).await?.remove(0))
}

/// Raises a team's configuration revision, stores the team as it now is, and reports the change.
pub(super) async fn record_revision(cx: &mut Cx, id: TeamId) -> Result<Team> {
    let revision = cx
        .tenant()
        .bump_team_revision(id.uuid())
        .await
        .map_err(internal)?;
    let team = load_team(cx, id).await?;
    store_revision(cx, &team, revision, ChangeKind::Updated).await?;
    Ok(team)
}

async fn store_revision(cx: &mut Cx, team: &Team, revision: i64, kind: ChangeKind) -> Result<()> {
    let snapshot = serde_json::to_value(team).map_err(internal)?;
    let author = member_of(cx);
    cx.tenant()
        .insert_team_revision(team.id.uuid(), revision, &snapshot, Some(author.uuid()))
        .await
        .map_err(internal)?;
    team.changed(cx, kind)
}

pub(super) fn disciplines(values: Vec<String>) -> Result<Vec<String>> {
    let mut checked: Vec<String> = Vec::new();
    for value in values {
        let value = check_slug("disciplines", &value)?.to_owned();
        if !checked.contains(&value) {
            checked.push(value);
        }
    }
    if checked.len() > MAX_DISCIPLINES {
        return Err(Error::invalid_input(format!(
            "disciplines: at most {MAX_DISCIPLINES}"
        )));
    }
    Ok(checked)
}

pub(super) fn grants(values: Vec<TeamGrant>) -> Result<Vec<(String, String)>> {
    let mut checked: Vec<(String, String)> = Vec::new();
    for grant in values {
        if !GRANTABLE.contains(&grant.capability.as_str()) {
            return Err(Error::invalid_input(format!(
                "grants: {} is not a capability group; the groups are {}",
                grant.capability,
                GRANTABLE.join(", ")
            )));
        }
        if !grant.scope.trim().is_empty() {
            return Err(Error::invalid_input(format!(
                "grants: {} was given the scope '{}', which limits nothing: a grant is limited by its capability group alone. Send the capability without a scope.",
                grant.capability,
                grant.scope.trim()
            )));
        }
        let entry = (grant.capability, String::new());
        if !checked.contains(&entry) {
            checked.push(entry);
        }
    }
    Ok(checked)
}

fn structure_conflict(error: gremlet_db::Error) -> Error {
    if let Some(message) = team_tree_violation(&error) {
        return Error::conflict(message);
    }
    match unique_violation(&error) {
        Some("team_project_id_slug_key") => {
            Error::conflict("a team of this project already has this slug")
        }
        _ => internal(error),
    }
}

pub(super) async fn require_member(cx: &mut Cx, field: &str, id: MemberId) -> Result<()> {
    match cx
        .tenant()
        .member_active(id.uuid())
        .await
        .map_err(internal)?
    {
        Some(true) => Ok(()),
        Some(false) => Err(Error::invalid_input(format!(
            "{field} is deactivated: choose an active member"
        ))),
        None => Err(Error::not_found(format!(
            "{field} is not a member of the organization"
        ))),
    }
}

pub(super) async fn require_worker(cx: &mut Cx, id: WorkerId) -> Result<()> {
    if cx
        .tenant()
        .worker_exists(id.uuid())
        .await
        .map_err(internal)?
    {
        return Ok(());
    }
    Err(Error::not_found(
        "target_worker_id is not a worker of the organization",
    ))
}

pub(super) async fn require_parent(cx: &mut Cx, id: TeamId) -> Result<()> {
    let parent = load_team(cx, id).await.map_err(|error| match error.code {
        gremlet_core::ErrorCode::NotFound => Error::not_found("parent_team_id is not a team"),
        _ => error,
    })?;
    if parent.archived_at.is_some() {
        return Err(Error::conflict("the parent team is archived"));
    }
    Ok(())
}

/// The level a team or an agent is set to for one repository (TEAM-20).
#[derive(Debug, Clone, Copy, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RepositoryAccess {
    /// The repository, one of the team's project's.
    pub repository_id: ProjectRepositoryId,
    /// write (it reads, branches, commits, pushes, and opens pull requests), read (it reads, builds,
    /// and tests), or none (no checkout).
    pub repo_access: RepoAccess,
}

/// Reads the per-repository access a row carries, by repository id.
pub(crate) fn repositories_of(value: &Value) -> Result<BTreeMap<ProjectRepositoryId, RepoAccess>> {
    let object = value
        .as_object()
        .ok_or_else(|| Error::internal("a stored repository access is not an object"))?;
    object
        .iter()
        .map(|(id, level)| {
            let id = ProjectRepositoryId::from_uuid(uuid::Uuid::parse_str(id).map_err(|_| {
                Error::internal("a stored repository access has an id that is not a uuid")
            })?);
            let level = level
                .as_str()
                .and_then(|level| level.parse().ok())
                .ok_or_else(|| Error::internal("a stored repository access has no level"))?;
            Ok((id, level))
        })
        .collect()
}

/// Checks a per-repository access list someone is setting and returns the rows to store: each
/// repository of the project, named at most once, and an agent's never above its team's for that
/// repository. A repository the list does not name takes the level of the team or the agent above
/// it.
pub(super) async fn repository_access(
    cx: &mut Cx,
    project_id: ProjectId,
    access: &[RepositoryAccess],
    team: Option<&Team>,
) -> Result<Vec<(uuid::Uuid, String)>> {
    let repositories = cx
        .tenant()
        .list_project_repositories(&[project_id.uuid()])
        .await
        .map_err(internal)?;
    let mut rows: Vec<(uuid::Uuid, String)> = Vec::with_capacity(access.len());
    for entry in access {
        let id = entry.repository_id.uuid();
        if !repositories.iter().any(|repository| repository.id == id) {
            return Err(Error::not_found(format!(
                "no repository of the project has the id {}",
                entry.repository_id
            )));
        }
        if rows.iter().any(|(named, _)| *named == id) {
            return Err(Error::invalid_input(format!(
                "repositories names {} twice",
                entry.repository_id
            )));
        }
        if let Some(team) = team {
            let ceiling = team
                .repositories
                .get(&entry.repository_id)
                .copied()
                .unwrap_or(team.repo_access);
            if entry.repo_access.rank() > ceiling.rank() {
                return Err(Error::invalid_input(format!(
                    "an agent's access to {} cannot be above its team's {}, only at or below it",
                    entry.repository_id,
                    ceiling.as_str()
                )));
            }
        }
        rows.push((id, entry.repo_access.as_str().to_owned()));
    }
    Ok(rows)
}

/// A new team.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TeamCreateInput {
    /// The project the team lives in.
    pub project_id: ProjectId,
    /// The display name, 1 to 200 characters.
    pub name: String,
    /// The team's handle, unique in the project: lowercase letters, digits, and hyphens. Defaults to
    /// one made from the name.
    pub slug: Option<String>,
    /// What the team is for.
    pub purpose: Option<String>,
    /// The harness every agent of the team runs on.
    pub harness: Harness,
    /// Pins the harness version.
    pub harness_version_pin: Option<String>,
    /// The disciplines the team works in, such as engineering. Rules are addressed to them.
    pub disciplines: Option<Vec<String>>,
    /// Instructions for the whole team. Markdown.
    pub instructions: Option<String>,
    /// What the team may do to the project's repositories. Defaults to none.
    pub repo_access: Option<RepoAccess>,
    /// The team's own level for each repository of its project, over `repo_access` (TEAM-20): a
    /// repository it does not name takes the team's level.
    pub repositories: Option<Vec<RepositoryAccess>>,
    /// Standing (the default) or on demand.
    pub origin: Option<TeamOrigin>,
    /// The team this one reports to, in any project. Without it the team reports to a member.
    pub parent_team_id: Option<TeamId>,
    /// The member a team at the top reports to. Defaults to the caller. Not with a parent team.
    pub reports_to_member_id: Option<MemberId>,
    /// Runs the team on one worker. Not with target_pool.
    pub target_worker_id: Option<WorkerId>,
    /// Runs the team on a pool. Not with target_worker_id. Without either, the project's default
    /// pool decides.
    pub target_pool: Option<String>,
    /// The member whose accounts pay for the team's runs. Defaults to the caller.
    pub responsible_member_id: Option<MemberId>,
    /// Who can see the team. Defaults to organization.
    pub visibility: Option<Visibility>,
    /// Settings, a JSON object. `guards` narrows the organization's run guards for the team
    /// (RUN-16): the same values as organization_settings.update takes, and the smaller one holds.
    pub settings: Option<Value>,
    /// The capability groups the team gets beyond the defaults.
    pub grants: Option<Vec<TeamGrant>>,
    /// The team's lead.
    pub lead: AgentSpec,
}

pub struct TeamCreate;

impl Operation for TeamCreate {
    type Input = TeamCreateInput;
    type Output = Team;

    const DEF: OperationDef = OperationDef {
        name: "team.create",
        summary: "Create a team",
        description: "Creates a team with its lead in a project and returns it with its roster. \
            The team reports to another team, in any project, or to a member; the org chart is a \
            tree at most 16 levels deep. A team runs on one harness and, until it names a worker or \
            a pool, on the project's default pool. Owners, admins, and teams granted teams.manage.",
        http: HttpBinding::post("/v1/teams").created(),
        capability: Capability::Teams,
        effect: Effect::Write,
        exposure: Exposure::ALL,
        example: r#"{"project_id": "prj_019ad6a0c3e47b2a9f1d5e8c4b7a6d30", "name": "Development", "harness": "oh_my_pi", "disciplines": ["engineering"], "repo_access": "write", "lead": {"name": "Pip", "role_description": "Leads the development team.", "model": "anthropic/claude-sonnet-5-5"}}"#,
    };

    async fn authorize(cx: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(managers_only(cx, Self::DEF.capability, "create teams"))
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        team_sets_visibility(cx, input.visibility, true)?;
        if let Some(parent) = input.parent_team_id {
            require_parent(cx, parent).await?;
            team_places(cx, parent).await?;
        }
        create_team(cx, input, &[], None).await
    }
}

/// The template version a new team is instantiated from, and the child entry it fills.
pub(super) struct TemplateLink {
    pub(super) version_id: uuid::Uuid,
    pub(super) child_id: Option<uuid::Uuid>,
}

/// Creates a team with its lead and roster, linked to the template version it comes from, and
/// records its first revision.
pub(super) async fn create_team(
    cx: &mut Cx,
    input: TeamCreateInput,
    roster: &[AgentSpec],
    template: Option<TemplateLink>,
) -> Result<Team> {
    {
        let name = required("name", &input.name, NAME_MAX_CHARS)?;
        let slug = match input.slug.as_deref() {
            Some(slug) => check_slug("slug", slug)?.to_owned(),
            None => slugify(name),
        };
        check_slug("slug", &slug).map_err(|_| {
            Error::invalid_input("name has no letters or digits to make a slug from; pass slug")
        })?;
        let purpose = optional("purpose", input.purpose.as_deref(), PURPOSE_MAX_CHARS)?;
        let instructions = optional(
            "instructions",
            input.instructions.as_deref(),
            INSTRUCTIONS_MAX_CHARS,
        )?;
        let pin = input
            .harness_version_pin
            .as_deref()
            .map(|pin| required("harness_version_pin", pin, 100))
            .transpose()?;
        let disciplines = disciplines(input.disciplines.unwrap_or_default())?;
        let grants = grants(input.grants.unwrap_or_default())?;
        let settings = settings(input.settings)?.unwrap_or_else(|| serde_json::json!({}));
        check_compaction(input.harness, &settings)?;
        guards::check_guards(&settings["guards"])?;
        let target_pool = pool(input.target_pool.as_deref())?;
        if input.target_worker_id.is_some() && target_pool.is_some() {
            return Err(Error::invalid_input(
                "a team runs on a worker or on a pool, not both",
            ));
        }
        if input.parent_team_id.is_some() && input.reports_to_member_id.is_some() {
            return Err(Error::invalid_input(
                "a team reports to a team or to a member, not both",
            ));
        }
        let project = load_project(cx, input.project_id).await?;
        if project.archived_at.is_some() {
            return Err(Error::conflict("the project is archived"));
        }
        let caller = member_of(cx);
        let reports_to = match input.parent_team_id {
            Some(parent) => {
                require_parent(cx, parent).await?;
                None
            }
            None => Some(input.reports_to_member_id.unwrap_or(caller)),
        };
        if let Some(member) = reports_to {
            require_member(cx, "reports_to_member_id", member).await?;
        }
        let responsible = input.responsible_member_id.unwrap_or(caller);
        require_member(cx, "responsible_member_id", responsible).await?;
        if let Some(worker) = input.target_worker_id {
            require_worker(cx, worker).await?;
        }
        let repo_access = input.repo_access.unwrap_or(RepoAccess::None);
        let access = repository_access(
            cx,
            input.project_id,
            input.repositories.as_deref().unwrap_or_default(),
            None,
        )
        .await?;
        let pairs: Vec<(uuid::Uuid, &str)> = access
            .iter()
            .map(|(repository_id, level)| (*repository_id, level.as_str()))
            .collect();
        let id = TeamId::new();
        cx.tenant()
            .lock_team_chain(id.uuid(), input.parent_team_id.map(TeamId::uuid))
            .await
            .map_err(internal)?;
        let row = cx
            .tenant()
            .insert_team(&NewTeam {
                id: id.uuid(),
                project_id: input.project_id.uuid(),
                parent_team_id: input.parent_team_id.map(TeamId::uuid),
                reports_to_member_id: reports_to.map(MemberId::uuid),
                name,
                slug: &slug,
                purpose,
                harness: input.harness.as_str(),
                harness_version_pin: pin,
                disciplines: &disciplines,
                instructions,
                repo_access: repo_access.as_str(),
                origin: input.origin.unwrap_or(TeamOrigin::Standing).as_str(),
                target_worker_id: input.target_worker_id.map(WorkerId::uuid),
                target_pool,
                responsible_member_id: responsible.uuid(),
                visibility: input
                    .visibility
                    .unwrap_or(Visibility::Organization)
                    .as_str(),
                settings: &settings,
            })
            .await
            .map_err(structure_conflict)?;
        let revision = row.config_revision;
        cx.tenant()
            .replace_team_grants(id.uuid(), &grants)
            .await
            .map_err(internal)?;
        if let Some(link) = template {
            cx.tenant()
                .set_team_template(id.uuid(), link.version_id, link.child_id)
                .await
                .map_err(internal)?;
        }
        if !pairs.is_empty() {
            cx.tenant()
                .set_team_repository_access(id.uuid(), input.project_id.uuid(), &pairs)
                .await
                .map_err(internal)?;
        }
        let team = load_team(cx, id).await?;
        insert_agent(cx, &team, AgentKind::Lead, &input.lead).await?;
        for agent in roster {
            insert_agent(cx, &team, AgentKind::Subagent, agent).await?;
        }
        let team = load_team(cx, id).await?;
        store_revision(cx, &team, revision, ChangeKind::Created).await?;
        Ok(team)
    }
}

/// The team to read.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TeamGetInput {
    /// The team's identifier.
    pub team_id: TeamId,
}

pub struct TeamGet;

impl Operation for TeamGet {
    type Input = TeamGetInput;
    type Output = Team;

    const DEF: OperationDef = OperationDef {
        name: "team.get",
        summary: "Get a team",
        description: "Returns one team the caller can see, with its grants and its roster.",
        http: HttpBinding::get("/v1/teams/{team_id}"),
        capability: Capability::Issues,
        effect: Effect::Read,
        exposure: Exposure::ALL,
        example: r#"{"team_id": "team_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        load_team(cx, input.team_id).await
    }
}

/// Which teams to list.
#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TeamListInput {
    /// Only teams of this project.
    pub project_id: Option<ProjectId>,
    /// Only teams that report to this team.
    pub parent_team_id: Option<TeamId>,
    /// Include archived teams. Defaults to false.
    pub include_archived: Option<bool>,
    /// How many teams to return, 1 to 200. Defaults to 50.
    #[schemars(range(min = 1, max = 200))]
    pub limit: Option<u32>,
    /// The next_cursor of the previous page.
    pub cursor: Option<String>,
}

/// One page of teams, newest first.
#[derive(Debug, Serialize, JsonSchema)]
pub struct TeamPage {
    /// The teams on this page.
    pub items: Vec<Team>,
    /// Pass as cursor to get the next page. Null on the last page.
    pub next_cursor: Option<String>,
}

pub struct TeamList;

impl Operation for TeamList {
    type Input = TeamListInput;
    type Output = TeamPage;

    const DEF: OperationDef = OperationDef {
        name: "team.list",
        summary: "List teams",
        description: "Lists the teams of the current organization that the caller can see, newest \
            first, optionally of one project or reporting to one team, without the archived ones \
            unless asked. Each comes with its grants and roster. Pages with next_cursor.",
        http: HttpBinding::get("/v1/teams"),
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
            .map(decode_cursor::<TeamId>)
            .transpose()?;
        let filter = TeamFilter {
            project_id: input.project_id.map(ProjectId::uuid),
            parent_team_id: input.parent_team_id.map(TeamId::uuid),
            include_archived: input.include_archived.unwrap_or(false),
            sight: sight(cx),
        };
        let mut rows = cx
            .tenant()
            .list_teams(&filter, before.map(TeamId::uuid), i64::from(limit) + 1)
            .await
            .map_err(internal)?;
        let more = rows.len() > limit as usize;
        rows.truncate(limit as usize);
        let next_cursor = rows
            .last()
            .filter(|_| more)
            .map(|row| encode_cursor(TeamId::from_uuid(row.id)));
        Ok(TeamPage {
            items: hydrate(cx, rows).await?,
            next_cursor,
        })
    }
}

/// Changes to a team. Fields left out stay as they are.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TeamUpdateInput {
    /// The team's identifier.
    pub team_id: TeamId,
    /// The display name.
    pub name: Option<String>,
    /// What the team is for.
    pub purpose: Option<String>,
    /// The harness every agent of the team runs on.
    pub harness: Option<Harness>,
    /// Pins the harness version. Null removes the pin.
    #[serde(
        default,
        deserialize_with = "patch",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(with = "Option<String>")]
    pub harness_version_pin: Option<Option<String>>,
    /// The disciplines the team works in. Replaces the list.
    pub disciplines: Option<Vec<String>>,
    /// Instructions for the whole team. Markdown.
    pub instructions: Option<String>,
    /// What the team may do to the project's repositories.
    pub repo_access: Option<RepoAccess>,
    /// The team's own level for each repository of its project, over `repo_access` (TEAM-20).
    /// Replaces the rows it has; an empty list clears them.
    pub repositories: Option<Vec<RepositoryAccess>>,
    /// Runs the team on one worker. Null clears it; naming a worker clears the pool.
    #[serde(
        default,
        deserialize_with = "patch",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(with = "Option<WorkerId>")]
    pub target_worker_id: Option<Option<WorkerId>>,
    /// Runs the team on a pool. Null clears it; naming a pool clears the worker.
    #[serde(
        default,
        deserialize_with = "patch",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(with = "Option<String>")]
    pub target_pool: Option<Option<String>>,
    /// The member whose accounts pay for the team's runs.
    pub responsible_member_id: Option<MemberId>,
    /// Who can see the team.
    pub visibility: Option<Visibility>,
    /// Settings, a JSON object. Replaces the settings as a whole. `guards` narrows the
    /// organization's run guards for the team (RUN-16): the smaller value holds.
    pub settings: Option<Value>,
    /// The capability groups granted to the team. Replaces the list.
    pub grants: Option<Vec<TeamGrant>>,
}

pub struct TeamUpdate;

impl Operation for TeamUpdate {
    type Input = TeamUpdateInput;
    type Output = Team;

    const DEF: OperationDef = OperationDef {
        name: "team.update",
        summary: "Edit a team",
        description: "Changes a team's name, purpose, harness, disciplines, instructions, repository \
            access, target, responsible member, visibility, settings, or grants and returns it with \
            its roster. Fields left out stay as they are. The team's configuration revision rises \
            and the change takes effect at its next run. Use team.move to change whom it reports to. \
            Owners, admins, and teams granted teams.manage.",
        http: HttpBinding::post("/v1/teams/{team_id}/update"),
        capability: Capability::Teams,
        effect: Effect::Write,
        exposure: Exposure::ALL,
        example: r#"{"team_id": "team_019ad6a0c3e47b2a9f1d5e8c4b7a6d30", "purpose": "Builds and reviews the product.", "grants": [{"capability": "pull_requests"}]}"#,
    };

    async fn authorize(cx: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(managers_only(cx, Self::DEF.capability, "edit teams"))
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let current = load_team(cx, input.team_id).await?;
        let access = match input.repositories.as_deref() {
            Some(list) => Some(repository_access(cx, current.project_id, list, None).await?),
            None => None,
        };
        team_sets_visibility(cx, input.visibility, false)?;
        let name = input
            .name
            .as_deref()
            .map(|name| required("name", name, NAME_MAX_CHARS))
            .transpose()?;
        let purpose = input
            .purpose
            .as_deref()
            .map(|text| optional("purpose", Some(text), PURPOSE_MAX_CHARS))
            .transpose()?;
        let instructions = input
            .instructions
            .as_deref()
            .map(|text| optional("instructions", Some(text), INSTRUCTIONS_MAX_CHARS))
            .transpose()?;
        let pin = match &input.harness_version_pin {
            Some(Some(pin)) => Some(Some(required("harness_version_pin", pin, 100)?)),
            Some(None) => Some(None),
            None => None,
        };
        let disciplines = input.disciplines.map(disciplines).transpose()?;
        let grants = input.grants.map(grants).transpose()?;
        let settings = settings(input.settings)?;
        check_compaction(
            input.harness.unwrap_or(current.harness),
            settings.as_ref().unwrap_or(&current.settings),
        )?;
        guards::check_guards(&settings.as_ref().unwrap_or(&current.settings)["guards"])?;
        let pool_change = match &input.target_pool {
            Some(Some(value)) => Some(pool(Some(value))?),
            Some(None) => Some(None),
            None => None,
        };
        let worker_change = input
            .target_worker_id
            .map(|worker| worker.map(WorkerId::uuid));
        let target = match (worker_change, pool_change) {
            (None, None) => None,
            (Some(Some(_)), Some(Some(_))) => {
                return Err(Error::invalid_input(
                    "a team runs on a worker or on a pool, not both",
                ));
            }
            (Some(Some(worker)), _) => Some((Some(worker), None)),
            (_, Some(Some(pool))) => Some((None, Some(pool))),
            (worker, pool) => Some((
                worker.unwrap_or(current.target_worker_id.map(WorkerId::uuid)),
                pool.unwrap_or(current.target_pool.as_deref()),
            )),
        };
        if let Some((Some(worker), _)) = target {
            require_worker(cx, WorkerId::from_uuid(worker)).await?;
        }
        if let Some(member) = input.responsible_member_id {
            require_member(cx, "responsible_member_id", member).await?;
        }
        cx.tenant()
            .update_team(
                input.team_id.uuid(),
                &TeamChanges {
                    name,
                    purpose,
                    harness: input.harness.map(Harness::as_str),
                    harness_version_pin: pin,
                    disciplines: disciplines.as_deref(),
                    instructions,
                    repo_access: input.repo_access.map(RepoAccess::as_str),
                    target,
                    responsible_member_id: input.responsible_member_id.map(MemberId::uuid),
                    visibility: input.visibility.map(Visibility::as_str),
                    settings: settings.as_ref(),
                },
            )
            .await
            .map_err(internal)?
            .ok_or_else(|| Error::not_found("no team has this id"))?;
        if let Some(grants) = grants {
            cx.tenant()
                .replace_team_grants(input.team_id.uuid(), &grants)
                .await
                .map_err(internal)?;
        }
        if let Some(access) = access {
            let rows: Vec<(uuid::Uuid, &str)> = access
                .iter()
                .map(|(repository_id, level)| (*repository_id, level.as_str()))
                .collect();
            cx.tenant()
                .set_team_repository_access(input.team_id.uuid(), current.project_id.uuid(), &rows)
                .await
                .map_err(internal)?;
        }
        let team = record_revision(cx, input.team_id).await?;
        if current.visibility == Visibility::Organization && team.visibility == Visibility::Private
        {
            cx.changed(Change::removed(
                "team",
                team.id.uuid(),
                team.id,
                Audience::lost_team(None, team.id),
            )?);
        }
        Ok(team)
    }
}

/// The team to move and where it reports from now on.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TeamMoveInput {
    /// The team's identifier.
    pub team_id: TeamId,
    /// The team it reports to, in any project.
    pub parent_team_id: Option<TeamId>,
    /// The member it reports to, for a team at the top of the chart.
    pub reports_to_member_id: Option<MemberId>,
}

pub struct TeamMove;

impl Operation for TeamMove {
    type Input = TeamMoveInput;
    type Output = Team;

    const DEF: OperationDef = OperationDef {
        name: "team.move",
        summary: "Change whom a team reports to",
        description: "Moves a team, with everything under it, to report to another team in any \
            project or to a member, and returns it. Give exactly one of parent_team_id and \
            reports_to_member_id. A move that would make a team report to its own subordinate, or \
            make the chart deeper than 16 levels, is refused with a conflict. Owners, admins, and teams granted teams.manage.",
        http: HttpBinding::post("/v1/teams/{team_id}/move"),
        capability: Capability::Teams,
        effect: Effect::Write,
        exposure: Exposure::ALL,
        example: r#"{"team_id": "team_019ad6a0c3e47b2a9f1d5e8c4b7a6d30", "parent_team_id": "team_019ad6a0c3e47b2a9f1d5e8c4b7a6d32"}"#,
    };

    async fn authorize(cx: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(managers_only(cx, Self::DEF.capability, "move teams"))
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        if input.parent_team_id.is_some() == input.reports_to_member_id.is_some() {
            return Err(Error::invalid_input(
                "give exactly one of parent_team_id and reports_to_member_id",
            ));
        }
        load_team(cx, input.team_id).await?;
        if let Some(parent) = input.parent_team_id {
            require_parent(cx, parent).await?;
            team_places(cx, parent).await?;
        }
        if let Some(member) = input.reports_to_member_id {
            require_member(cx, "reports_to_member_id", member).await?;
        }
        cx.tenant()
            .lock_team_chain(input.team_id.uuid(), input.parent_team_id.map(TeamId::uuid))
            .await
            .map_err(internal)?;
        cx.tenant()
            .move_team(
                input.team_id.uuid(),
                input.parent_team_id.map(TeamId::uuid),
                input.reports_to_member_id.map(MemberId::uuid),
            )
            .await
            .map_err(structure_conflict)?
            .ok_or_else(|| Error::not_found("no team has this id"))?;
        release_and_report_outlived_pauses(cx).await?;
        record_revision(cx, input.team_id).await
    }
}

/// Releases the pauses a team no longer has authority over after a team moved or left, and
/// reports them.
async fn release_and_report_outlived_pauses(cx: &mut Cx) -> Result<()> {
    let mut changes = Vec::new();
    release_outlived_pauses(cx.tenant(), &mut changes).await?;
    for change in changes {
        cx.changed(change);
    }
    Ok(())
}

/// The team to archive.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TeamArchiveInput {
    /// The team's identifier.
    pub team_id: TeamId,
}

pub struct TeamArchive;

impl Operation for TeamArchive {
    type Input = TeamArchiveInput;
    type Output = Team;

    const DEF: OperationDef = OperationDef {
        name: "team.archive",
        summary: "Archive a team",
        description: "Archives a team and its agents for good: it leaves the lists and takes no new \
            work, and its history stays. Its open issues become unassigned, so that they can be \
            assigned or routed again. A team with a run that has not ended cannot be archived; \
            stop the run or let it end first. A team with teams reporting to it that are not \
            archived cannot be archived either; move or archive those first. Archiving an archived \
            team changes nothing. Owners, admins, and teams granted teams.manage.",
        http: HttpBinding::post("/v1/teams/{team_id}/archive"),
        capability: Capability::Teams,
        effect: Effect::Write,
        exposure: Exposure::ALL,
        example: r#"{"team_id": "team_019ad6a0c3e47b2a9f1d5e8c4b7a6d31"}"#,
    };

    async fn authorize(cx: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(managers_only(cx, Self::DEF.capability, "archive teams"))
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        load_team(cx, input.team_id).await?;
        if cx
            .tenant()
            .active_run_of_team(input.team_id.uuid())
            .await
            .map_err(internal)?
            .is_some()
        {
            return Err(Error::conflict(
                "the team has a run that has not ended; stop it or let it end first",
            ));
        }
        let reporting = cx
            .tenant()
            .count_active_subteams(input.team_id.uuid())
            .await
            .map_err(internal)?;
        if reporting > 0 {
            return Err(Error::conflict(format!(
                "{reporting} teams that are not archived report to this team"
            )));
        }
        cx.tenant()
            .archive_team(input.team_id.uuid())
            .await
            .map_err(internal)?
            .ok_or_else(|| Error::not_found("no team has this id"))?;
        let unassigned = cx
            .tenant()
            .unassign_open_issues_of_team(input.team_id.uuid())
            .await
            .map_err(internal)?;
        let viewer = member_of(cx).uuid();
        for issue in unassigned {
            if let Some(issue) = issue_view(cx.tenant(), issue, viewer).await? {
                cx.changed(issue.change(ChangeKind::Updated)?);
            }
        }
        release_and_report_outlived_pauses(cx).await?;
        record_revision(cx, input.team_id).await
    }
}
