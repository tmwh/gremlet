use std::collections::BTreeMap;

use gremlet_core::context::Selector;
use gremlet_core::id::{MemberId, ProjectId, ProjectRepositoryId};
use gremlet_core::model::{GitProvider, LoadMode, Visibility};
use gremlet_core::timestamp::Timestamp;
use gremlet_core::{Error, Result};
use gremlet_db::{
    NewProject, NewProjectRepository, ProjectChanges, ProjectRepositoryRow, ProjectRow,
    unique_violation,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::structure::{
    decode_cursor, encode_cursor, managers_only, optional, patch, required, settings, sight,
    team_sets_visibility,
};
use super::worker::{limit, pool};
use crate::context::NATIVE_INSTRUCTIONS;
use crate::operation::{
    Audience, Capability, Change, ChangeKind, Cx, Decision, Effect, Exposure, HttpBinding,
    Operation, OperationDef,
};
use crate::platform::internal;
use gremlet_db::Sight;

const NAME_MAX_CHARS: usize = 200;
const INSTRUCTIONS_MAX_CHARS: usize = 50_000;
const REMOTE_URL_MAX_CHARS: usize = 2000;
const KEY_MAX_CHARS: usize = 10;

/// A repository attached to a project.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct ProjectRepository {
    /// The repository's identifier.
    pub id: ProjectRepositoryId,
    /// The project it belongs to.
    pub project_id: ProjectId,
    /// How the repository is reached: `github` through the GitHub App, or a plain `git` remote.
    pub provider: GitProvider,
    /// The remote's URL.
    pub remote_url: String,
    /// GitHub's numeric identifier of the repository. Null for a plain git remote.
    pub github_repository_id: Option<i64>,
    /// The branch work starts from and lands on.
    pub default_branch: String,
    /// When the repository was attached.
    pub created_at: Timestamp,
}

impl ProjectRepository {
    pub(super) fn from_row(row: ProjectRepositoryRow) -> Result<Self> {
        Ok(Self {
            id: ProjectRepositoryId::from_uuid(row.id),
            project_id: ProjectId::from_uuid(row.project_id),
            provider: row.provider.parse().map_err(internal)?,
            remote_url: row.remote_url,
            github_repository_id: row.github_repository_id,
            default_branch: row.default_branch,
            created_at: row.created_at.into(),
        })
    }
}

/// A project: the unit that holds repositories, teams, and issues.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Project {
    /// The project's identifier.
    pub id: ProjectId,
    /// The prefix of the project's issue keys, as in `GRM`.
    pub key: String,
    /// The display name.
    pub name: String,
    /// Instructions every team in the project reads. Markdown.
    pub instructions: String,
    /// The pool of workers new teams run on unless they name another. Null: any worker.
    pub default_pool: Option<String>,
    /// Who can see the project.
    pub visibility: Visibility,
    /// Settings: branch naming, commit authorship, merge policy, autonomy level, `accepts_hires`.
    pub settings: Value,
    /// The repositories attached to the project. A project needs none.
    pub repositories: Vec<ProjectRepository>,
    /// The member who created the project.
    pub created_by_member_id: Option<MemberId>,
    /// When the project was created.
    pub created_at: Timestamp,
    /// When the project last changed.
    pub updated_at: Timestamp,
    /// When the project was archived. Null while it is active.
    pub archived_at: Option<Timestamp>,
}

impl Project {
    pub(super) fn from_row(row: ProjectRow, repositories: Vec<ProjectRepository>) -> Result<Self> {
        Ok(Self {
            id: ProjectId::from_uuid(row.id),
            key: row.key,
            name: row.name,
            instructions: row.instructions,
            default_pool: row.default_pool,
            visibility: row.visibility.parse().map_err(internal)?,
            settings: row.settings,
            repositories,
            created_by_member_id: row.created_by_member_id.map(MemberId::from_uuid),
            created_at: row.created_at.into(),
            updated_at: row.updated_at.into(),
            archived_at: row.archived_at.map(Into::into),
        })
    }

    fn changed(&self, cx: &mut Cx, kind: ChangeKind) -> Result<()> {
        cx.changed(Change::new(
            "project",
            self.id.uuid(),
            kind,
            format!("{} {}", self.key, self.name),
            self,
            Audience::project(self.id),
        )?);
        Ok(())
    }
}

/// Loads a project the caller may see, with its repositories.
pub(super) async fn load_project(cx: &mut Cx, id: ProjectId) -> Result<Project> {
    let sight = &sight(cx);
    let row = cx
        .tenant()
        .get_project(id.uuid(), sight)
        .await
        .map_err(internal)?
        .ok_or_else(|| Error::not_found("no project has this id"))?;
    let repositories = repositories_of(cx, &[row.id]).await?;
    Project::from_row(row, repositories)
}

/// A project as the platform itself reads it, private or not: for placement, which acts for
/// no principal.
pub(super) async fn platform_project(
    tenant: &mut gremlet_db::Tenant,
    id: ProjectId,
) -> Result<Project> {
    let row = tenant
        .get_project(id.uuid(), &Sight::all())
        .await
        .map_err(internal)?
        .ok_or_else(|| Error::not_found("no project has this id"))?;
    let repositories = tenant
        .list_project_repositories(&[row.id])
        .await
        .map_err(internal)?
        .into_iter()
        .map(ProjectRepository::from_row)
        .collect::<Result<Vec<_>>>()?;
    Project::from_row(row, repositories)
}

async fn repositories_of(cx: &mut Cx, ids: &[uuid::Uuid]) -> Result<Vec<ProjectRepository>> {
    cx.tenant()
        .list_project_repositories(ids)
        .await
        .map_err(internal)?
        .into_iter()
        .map(ProjectRepository::from_row)
        .collect()
}

pub(super) fn project_key(key: &str) -> Result<&str> {
    let key = key.trim();
    let mut chars = key.chars();
    let valid = chars.next().is_some_and(|c| c.is_ascii_uppercase())
        && key.len() <= KEY_MAX_CHARS
        && chars.all(|c| c.is_ascii_uppercase() || c.is_ascii_digit());
    if !valid {
        return Err(Error::invalid_input(
            "key must be 1 to 10 uppercase letters and digits and start with a letter, such as GRM",
        ));
    }
    Ok(key)
}

/// A key for a name: the initials of its words, or the first three letters of a single word.
fn derive_key(name: &str) -> String {
    let words: Vec<&str> = name
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    let letters: String = if words.len() >= 2 {
        words
            .iter()
            .filter_map(|word| word.chars().next())
            .take(4)
            .collect()
    } else {
        words
            .first()
            .copied()
            .unwrap_or_default()
            .chars()
            .take(3)
            .collect()
    };
    let key = letters.to_ascii_uppercase();
    if key.chars().next().is_some_and(|c| c.is_ascii_uppercase()) {
        key
    } else {
        "PRJ".to_owned()
    }
}

fn key_conflict(error: gremlet_db::Error) -> Error {
    match unique_violation(&error) {
        Some("project_org_id_key_key" | "project_key_org_id_key_key") => {
            Error::conflict("this key is or was used by a project in the organization")
        }
        _ => internal(error),
    }
}

/// A repository to attach.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RepositoryInput {
    /// `github` for a repository the GitHub App can reach, `git` for any other remote.
    pub provider: GitProvider,
    /// The remote's URL, such as `https://github.com/acme/app`.
    pub remote_url: String,
    /// The branch work starts from and lands on. Defaults to `main`.
    pub default_branch: Option<String>,
    /// GitHub's numeric identifier of the repository, for the `github` provider.
    pub github_repository_id: Option<i64>,
}

async fn attach_repository(
    cx: &mut Cx,
    project_id: ProjectId,
    input: &RepositoryInput,
) -> Result<ProjectRepository> {
    let remote_url = required("remote_url", &input.remote_url, REMOTE_URL_MAX_CHARS)?;
    if remote_url.chars().any(char::is_whitespace) {
        return Err(Error::invalid_input("remote_url must not contain spaces"));
    }
    if input.provider == GitProvider::Git && input.github_repository_id.is_some() {
        return Err(Error::invalid_input(
            "github_repository_id is only for the github provider",
        ));
    }
    let default_branch = required(
        "default_branch",
        input.default_branch.as_deref().unwrap_or("main"),
        255,
    )?;
    let row = cx
        .tenant()
        .insert_project_repository(&NewProjectRepository {
            id: ProjectRepositoryId::new().uuid(),
            project_id: project_id.uuid(),
            provider: input.provider.as_str(),
            remote_url,
            github_repository_id: input.github_repository_id,
            default_branch,
        })
        .await
        .map_err(|error| match unique_violation(&error) {
            Some("project_repository_project_id_remote_url_key") => {
                Error::conflict("this repository is already attached to the project")
            }
            _ => internal(error),
        })?;
    let repository = ProjectRepository::from_row(row)?;
    cx.changed(Change::new(
        "project_repository",
        repository.id.uuid(),
        ChangeKind::Created,
        format!("{} {}", repository.id, repository.remote_url),
        &repository,
        Audience::project(repository.project_id),
    )?);
    Ok(repository)
}

/// A new project.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProjectCreateInput {
    /// The display name, 1 to 200 characters.
    pub name: String,
    /// The prefix of the project's issue keys: 1 to 10 uppercase letters and digits, starting with
    /// a letter. Defaults to one made from the name. A key is never reused in the organization.
    pub key: Option<String>,
    /// Instructions every team in the project reads. Markdown.
    pub instructions: Option<String>,
    /// The pool of workers new teams run on unless they name another.
    pub default_pool: Option<String>,
    /// Who can see the project. Defaults to `organization`.
    pub visibility: Option<Visibility>,
    /// Settings, a JSON object: branch naming, commit authorship, merge policy, autonomy level,
    /// `accepts_hires`.
    pub settings: Option<Value>,
    /// A repository to attach. A project needs none.
    pub repository: Option<RepositoryInput>,
}

pub struct ProjectCreate;

impl Operation for ProjectCreate {
    type Input = ProjectCreateInput;
    type Output = Project;

    const DEF: OperationDef = OperationDef {
        name: "project.create",
        summary: "Create a project",
        description: "Creates a project in the current organization, optionally with a repository, \
            and returns it. The project's key is the prefix of its issue keys; without one, Gremlet \
            derives it from the name and adds a digit when the key is taken. A project needs no \
            repository. Owners, admins, and teams granted projects.manage.",
        http: HttpBinding::post("/v1/projects").created(),
        capability: Capability::Projects,
        effect: Effect::Write,
        exposure: Exposure::ALL,
        example: r#"{"name": "Gremlet", "key": "GRM", "default_pool": "linux", "repository": {"provider": "github", "remote_url": "https://github.com/acme/gremlet", "default_branch": "master"}}"#,
    };

    async fn authorize(cx: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(managers_only(cx, Self::DEF.capability, "create projects"))
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        team_sets_visibility(cx, input.visibility, true)?;
        let name = required("name", &input.name, NAME_MAX_CHARS)?;
        let instructions = optional(
            "instructions",
            input.instructions.as_deref(),
            INSTRUCTIONS_MAX_CHARS,
        )?;
        let default_pool = pool(input.default_pool.as_deref())?;
        let settings = settings(input.settings)?.unwrap_or_else(|| serde_json::json!({}));
        let visibility = input.visibility.unwrap_or(Visibility::Organization);
        let key = match input.key.as_deref() {
            Some(key) => {
                let key = project_key(key)?.to_owned();
                if cx
                    .tenant()
                    .project_key_taken(&key)
                    .await
                    .map_err(internal)?
                {
                    return Err(Error::conflict(
                        "this key is or was used by a project in the organization",
                    ));
                }
                key
            }
            None => {
                let base = derive_key(name);
                let mut key = base.clone();
                let mut suffix = 1;
                while cx
                    .tenant()
                    .project_key_taken(&key)
                    .await
                    .map_err(internal)?
                {
                    suffix += 1;
                    let digits = suffix.to_string();
                    key = format!(
                        "{}{digits}",
                        &base[..base.len().min(KEY_MAX_CHARS - digits.len())]
                    );
                }
                key
            }
        };
        let member_id = cx.principal().member_id();
        let row = cx
            .tenant()
            .insert_project(&NewProject {
                id: ProjectId::new().uuid(),
                key: &key,
                name,
                instructions,
                default_pool,
                visibility: visibility.as_str(),
                settings: &settings,
                created_by_member_id: Some(member_id.uuid()),
            })
            .await
            .map_err(key_conflict)?;
        let id = ProjectId::from_uuid(row.id);
        let mut repositories = Vec::new();
        if let Some(repository) = &input.repository {
            repositories.push(attach_repository(cx, id, repository).await?);
        }
        let project = Project::from_row(row, repositories)?;
        project.changed(cx, ChangeKind::Created)?;
        Ok(project)
    }
}

/// The project to read.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProjectGetInput {
    /// The project's identifier.
    pub project_id: ProjectId,
}

pub struct ProjectGet;

impl Operation for ProjectGet {
    type Input = ProjectGetInput;
    type Output = Project;

    const DEF: OperationDef = OperationDef {
        name: "project.get",
        summary: "Get a project",
        description: "Returns one project of the current organization with its repositories. \
            A private project is visible to owners and admins, and to a team in it or below one.",
        http: HttpBinding::get("/v1/projects/{project_id}"),
        capability: Capability::Issues,
        effect: Effect::Read,
        exposure: Exposure::ALL,
        example: r#"{"project_id": "prj_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        load_project(cx, input.project_id).await
    }
}

/// Which projects to list.
#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProjectListInput {
    /// Include archived projects. Defaults to false.
    pub include_archived: Option<bool>,
    /// How many projects to return, 1 to 200. Defaults to 50.
    #[schemars(range(min = 1, max = 200))]
    pub limit: Option<u32>,
    /// The `next_cursor` of the previous page.
    pub cursor: Option<String>,
}

/// One page of projects, newest first.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ProjectPage {
    /// The projects on this page.
    pub items: Vec<Project>,
    /// Pass as `cursor` to get the next page. Null on the last page.
    pub next_cursor: Option<String>,
}

pub struct ProjectList;

impl Operation for ProjectList {
    type Input = ProjectListInput;
    type Output = ProjectPage;

    const DEF: OperationDef = OperationDef {
        name: "project.list",
        summary: "List projects",
        description: "Lists the projects of the current organization that the caller can see, \
            newest first, without the archived ones unless asked. Pages with next_cursor.",
        http: HttpBinding::get("/v1/projects"),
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
            .map(decode_cursor::<ProjectId>)
            .transpose()?;
        let sight = &sight(cx);
        let mut rows = cx
            .tenant()
            .list_projects(
                sight,
                input.include_archived.unwrap_or(false),
                before.map(ProjectId::uuid),
                i64::from(limit) + 1,
            )
            .await
            .map_err(internal)?;
        let more = rows.len() > limit as usize;
        rows.truncate(limit as usize);
        let next_cursor = rows
            .last()
            .filter(|_| more)
            .map(|row| encode_cursor(ProjectId::from_uuid(row.id)));
        let ids: Vec<_> = rows.iter().map(|row| row.id).collect();
        let mut repositories: BTreeMap<_, Vec<_>> = BTreeMap::new();
        for repository in repositories_of(cx, &ids).await? {
            repositories
                .entry(repository.project_id)
                .or_default()
                .push(repository);
        }
        let items = rows
            .into_iter()
            .map(|row| {
                let repositories = repositories
                    .remove(&ProjectId::from_uuid(row.id))
                    .unwrap_or_default();
                Project::from_row(row, repositories)
            })
            .collect::<Result<_>>()?;
        Ok(ProjectPage { items, next_cursor })
    }
}

/// Changes to a project. Fields left out stay as they are.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProjectUpdateInput {
    /// The project's identifier.
    pub project_id: ProjectId,
    /// The display name, 1 to 200 characters.
    pub name: Option<String>,
    /// A new key. The old key stays reserved and issue keys that used it keep resolving.
    pub key: Option<String>,
    /// Instructions every team in the project reads. Markdown.
    pub instructions: Option<String>,
    /// The default pool. Null clears it.
    #[serde(
        default,
        deserialize_with = "patch",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(with = "Option<String>")]
    pub default_pool: Option<Option<String>>,
    /// Who can see the project.
    pub visibility: Option<Visibility>,
    /// Settings, a JSON object. Replaces the settings as a whole.
    pub settings: Option<Value>,
}

pub struct ProjectUpdate;

impl Operation for ProjectUpdate {
    type Input = ProjectUpdateInput;
    type Output = Project;

    const DEF: OperationDef = OperationDef {
        name: "project.update",
        summary: "Edit a project",
        description: "Changes a project's name, key, instructions, default pool, visibility, or \
            settings and returns it. Fields left out stay as they are; a null default_pool clears \
            the pool. A new key retires the old one, which stays reserved. Owners, admins, and teams granted projects.manage.",
        http: HttpBinding::post("/v1/projects/{project_id}/update"),
        capability: Capability::Projects,
        effect: Effect::Write,
        exposure: Exposure::ALL,
        example: r#"{"project_id": "prj_019ad6a0c3e47b2a9f1d5e8c4b7a6d30", "instructions": "Prefer small pull requests."}"#,
    };

    async fn authorize(cx: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(managers_only(cx, Self::DEF.capability, "edit projects"))
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let current = load_project(cx, input.project_id).await?;
        team_sets_visibility(cx, input.visibility, false)?;
        let name = input
            .name
            .as_deref()
            .map(|name| required("name", name, NAME_MAX_CHARS))
            .transpose()?;
        let instructions = input
            .instructions
            .as_deref()
            .map(|text| optional("instructions", Some(text), INSTRUCTIONS_MAX_CHARS))
            .transpose()?;
        let default_pool = match &input.default_pool {
            Some(Some(value)) => Some(pool(Some(value))?),
            Some(None) => Some(None),
            None => None,
        };
        let settings = settings(input.settings)?;
        let new_key = input
            .key
            .as_deref()
            .map(project_key)
            .transpose()?
            .filter(|key| *key != current.key);
        if let Some(key) = new_key {
            if cx.tenant().project_key_taken(key).await.map_err(internal)? {
                return Err(Error::conflict(
                    "this key is or was used by a project in the organization",
                ));
            }
            cx.tenant()
                .change_project_key(input.project_id.uuid(), key)
                .await
                .map_err(key_conflict)?;
        }
        cx.tenant()
            .update_project(
                input.project_id.uuid(),
                &ProjectChanges {
                    name,
                    instructions,
                    default_pool,
                    visibility: input.visibility.map(Visibility::as_str),
                    settings: settings.as_ref(),
                },
            )
            .await
            .map_err(internal)?;
        let project = load_project(cx, input.project_id).await?;
        project.changed(cx, ChangeKind::Updated)?;
        if current.visibility == Visibility::Organization
            && project.visibility == Visibility::Private
        {
            cx.changed(Change::removed(
                "project",
                project.id.uuid(),
                project.id,
                Audience::lost_project(None, project.id),
            )?);
        }
        Ok(project)
    }
}

/// Who receives the repository's own instruction files.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NativeInstructionsMode {
    /// The engineering discipline; a team without discipline tags counts as inside.
    Default,
    /// The addressee in `to`, applied strictly.
    To,
    /// Nobody: every team in a checkout runs with the harness's switch that hides them.
    Off,
}

/// Who receives a project's native instruction files (section 20.8).
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProjectNativeInstructionsSetInput {
    /// The project's identifier.
    pub project_id: ProjectId,
    /// `default`, `to`, or `off`.
    pub mode: NativeInstructionsMode,
    /// With `to`: the addressee, as a rule's selector without labels or paths.
    pub to: Option<Value>,
}

pub struct ProjectNativeInstructionsSet;

impl Operation for ProjectNativeInstructionsSet {
    type Input = ProjectNativeInstructionsSetInput;
    type Output = Project;

    const DEF: OperationDef = OperationDef {
        name: "native_instructions.set",
        summary: "Choose who reads the repository's instruction files",
        description: "Sets who receives the instruction files a project's repository holds for \
            harnesses (AGENTS.md, CLAUDE.md, and the like). A team inside the addressee works in a \
            checkout and its harness reads the files itself; a team outside it works in a plain \
            directory without a checkout, and the effective context and the run's start say so. \
            `default` addresses the engineering discipline, and a team without discipline tags \
            counts as inside; `to` sets an addressee that is applied strictly; `off` addresses \
            nobody, so teams keep their checkouts and run with the files hidden. Owners and admins \
            only.",
        http: HttpBinding::post("/v1/projects/{project_id}/native-instructions"),
        capability: Capability::Projects,
        effect: Effect::Write,
        exposure: Exposure::ALL,
        example: r#"{"project_id": "prj_019ad6a0c3e47b2a9f1d5e8c4b7a6d30", "mode": "to", "to": {"disciplines": ["engineering", "qa"]}}"#,
    };

    async fn authorize(cx: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(managers_only(cx, Self::DEF.capability, "edit projects"))
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let value = match (input.mode, input.to) {
            (NativeInstructionsMode::To, Some(to)) => {
                let selector = Selector::parse(&to, LoadMode::Always)
                    .map_err(|error| Error::invalid_input(format!("to: {error}")))?;
                if selector.labels.is_some() {
                    return Err(Error::invalid_input(
                        "to: the native instruction files are addressed by discipline, team, or role, not by label",
                    ));
                }
                serde_json::json!({ "to": to })
            }
            (NativeInstructionsMode::To, None) => {
                return Err(Error::invalid_input("to is required with the mode to"));
            }
            (_, Some(_)) => {
                return Err(Error::invalid_input("to is given only with the mode to"));
            }
            (NativeInstructionsMode::Default, None) => Value::Null,
            (NativeInstructionsMode::Off, None) => Value::from("off"),
        };
        let current = load_project(cx, input.project_id).await?;
        let mut settings = current.settings;
        let Some(object) = settings.as_object_mut() else {
            return Err(Error::internal("project settings are not an object"));
        };
        if value.is_null() {
            object.remove(NATIVE_INSTRUCTIONS);
        } else {
            object.insert(NATIVE_INSTRUCTIONS.to_owned(), value);
        }
        cx.tenant()
            .update_project(
                input.project_id.uuid(),
                &ProjectChanges {
                    settings: Some(&settings),
                    ..ProjectChanges::default()
                },
            )
            .await
            .map_err(internal)?;
        let project = load_project(cx, input.project_id).await?;
        project.changed(cx, ChangeKind::Updated)?;
        Ok(project)
    }
}

/// The project to archive.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProjectArchiveInput {
    /// The project's identifier.
    pub project_id: ProjectId,
}

pub struct ProjectArchive;

impl Operation for ProjectArchive {
    type Input = ProjectArchiveInput;
    type Output = Project;

    const DEF: OperationDef = OperationDef {
        name: "project.archive",
        summary: "Archive a project",
        description: "Archives a project: it leaves the lists but its key stays reserved. A project \
            with teams that are not archived cannot be archived; archive the teams first. Archiving \
            an archived project changes nothing. Owners, admins, and teams granted projects.manage.",
        http: HttpBinding::post("/v1/projects/{project_id}/archive"),
        capability: Capability::Projects,
        effect: Effect::Write,
        exposure: Exposure::ALL,
        example: r#"{"project_id": "prj_019ad6a0c3e47b2a9f1d5e8c4b7a6d31"}"#,
    };

    async fn authorize(cx: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(managers_only(cx, Self::DEF.capability, "archive projects"))
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        load_project(cx, input.project_id).await?;
        let active = cx
            .tenant()
            .count_active_teams(input.project_id.uuid())
            .await
            .map_err(internal)?;
        if active > 0 {
            return Err(Error::conflict(format!(
                "the project still has {active} teams that are not archived"
            )));
        }
        cx.tenant()
            .archive_project(input.project_id.uuid())
            .await
            .map_err(internal)?;
        let project = load_project(cx, input.project_id).await?;
        project.changed(cx, ChangeKind::Updated)?;
        Ok(project)
    }
}

/// The repository to attach, and where.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProjectRepositoryAddInput {
    /// The project's identifier.
    pub project_id: ProjectId,
    /// github for a repository the GitHub App can reach, git for any other remote.
    pub provider: GitProvider,
    /// The remote's URL, such as https://github.com/acme/app.
    pub remote_url: String,
    /// The branch work starts from and lands on. Defaults to main.
    pub default_branch: Option<String>,
    /// GitHub's numeric identifier of the repository, for the github provider.
    pub github_repository_id: Option<i64>,
}

pub struct ProjectRepositoryAdd;

impl Operation for ProjectRepositoryAdd {
    type Input = ProjectRepositoryAddInput;
    type Output = ProjectRepository;

    const DEF: OperationDef = OperationDef {
        name: "project_repository.add",
        summary: "Attach a repository to a project",
        description: "Attaches a repository to a project and returns it. A project can have \
            several; the same remote cannot be attached twice. Owners, admins, and teams granted projects.manage.",
        http: HttpBinding::post("/v1/projects/{project_id}/repositories").created(),
        capability: Capability::Projects,
        effect: Effect::Write,
        exposure: Exposure::ALL,
        example: r#"{"project_id": "prj_019ad6a0c3e47b2a9f1d5e8c4b7a6d30", "provider": "git", "remote_url": "https://git.example.com/acme/docs.git"}"#,
    };

    async fn authorize(cx: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(managers_only(
            cx,
            Self::DEF.capability,
            "attach repositories",
        ))
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let project = load_project(cx, input.project_id).await?;
        if project.archived_at.is_some() {
            return Err(Error::conflict("the project is archived"));
        }
        let repository = RepositoryInput {
            provider: input.provider,
            remote_url: input.remote_url,
            default_branch: input.default_branch,
            github_repository_id: input.github_repository_id,
        };
        attach_repository(cx, input.project_id, &repository).await
    }
}

/// The project whose repositories to list.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProjectRepositoryListInput {
    /// The project's identifier.
    pub project_id: ProjectId,
}

/// The repositories of a project.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ProjectRepositoryPage {
    /// The repositories, oldest first.
    pub items: Vec<ProjectRepository>,
}

pub struct ProjectRepositoryList;

impl Operation for ProjectRepositoryList {
    type Input = ProjectRepositoryListInput;
    type Output = ProjectRepositoryPage;

    const DEF: OperationDef = OperationDef {
        name: "project_repository.list",
        summary: "List a project's repositories",
        description: "Lists the repositories attached to a project, oldest first.",
        http: HttpBinding::get("/v1/projects/{project_id}/repositories"),
        capability: Capability::Issues,
        effect: Effect::Read,
        exposure: Exposure::ALL,
        example: r#"{"project_id": "prj_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let project = load_project(cx, input.project_id).await?;
        Ok(ProjectRepositoryPage {
            items: project.repositories,
        })
    }
}

/// The repository to detach.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProjectRepositoryRemoveInput {
    /// The repository's identifier.
    pub repository_id: ProjectRepositoryId,
}

pub struct ProjectRepositoryRemove;

impl Operation for ProjectRepositoryRemove {
    type Input = ProjectRepositoryRemoveInput;
    type Output = ProjectRepository;

    const DEF: OperationDef = OperationDef {
        name: "project_repository.remove",
        summary: "Detach a repository from a project",
        description: "Detaches a repository from its project and returns it. The repository \
            itself is not touched. A repository on which issues own pull requests stays \
            attached. Owners, admins, and teams granted projects.manage.",
        http: HttpBinding::post("/v1/repositories/{repository_id}/remove"),
        capability: Capability::Projects,
        effect: Effect::Write,
        exposure: Exposure::ALL,
        example: r#"{"repository_id": "rep_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"}"#,
    };

    async fn authorize(cx: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(managers_only(
            cx,
            Self::DEF.capability,
            "detach repositories",
        ))
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let row = cx
            .tenant()
            .delete_project_repository(input.repository_id.uuid())
            .await
            .map_err(|error| match &error {
                gremlet_db::Error::Database(database)
                    if database.code().as_deref() == Some("23503") =>
                {
                    Error::conflict(
                        "issues own pull requests on this repository, so it stays attached",
                    )
                }
                _ => internal(error),
            })?
            .ok_or_else(|| Error::not_found("no repository has this id"))?;
        let repository = ProjectRepository::from_row(row)?;
        cx.changed(Change::new(
            "project_repository",
            repository.id.uuid(),
            ChangeKind::Deleted,
            format!("{} {}", repository.id, repository.remote_url),
            &repository,
            Audience::project(repository.project_id),
        )?);
        Ok(repository)
    }
}
