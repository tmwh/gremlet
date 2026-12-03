//! Team templates as trees (architecture section 9.11; ORG-2, ORG-11, ORG-16). A template is
//! named by its slug; its versions never change once published, and each is one team, its
//! node, with child entries that reference other templates at pinned versions. Instantiating
//! a version creates the standing teams of its subtree; the template file carries a version
//! and its whole closure from one organization to another. The built-in templates are in this
//! file, read-only, and stored in an organization only when a team or a template uses them.

use std::collections::{BTreeMap, BTreeSet};

use gremlet_core::context::{BODY_LIMIT_BYTES, Selector};
use gremlet_core::id::{MemberId, ProjectId, TeamId, WorkerId};
use gremlet_core::model::{
    AgentKind, ChildProject, Harness, LoadMode, RepoAccess, TeamOrigin, TemplateSource,
};
use gremlet_core::timestamp::Timestamp;
use gremlet_core::{Error, Result};
use gremlet_db::{
    NewRuleVersion, NewTemplate, NewTemplateChild, NewTemplateVersion, TemplateRow,
    TemplateVersionSummaryRow, template_tree_violation, unique_violation,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::agent::{AgentSpec, check_spec, member_of};
use super::project::{Project, ProjectCreate, ProjectCreateInput, load_project, project_key};
use super::rule::{check_description, create_team_rule, team_rules};
use super::structure::{check_slug, managers_only, optional, required, slugify};
use super::team::{
    INSTRUCTIONS_MAX_CHARS, NAME_MAX_CHARS, PURPOSE_MAX_CHARS, RepositoryAccess, Team,
    TeamCreateInput, TeamGrant, TemplateLink, create_team, disciplines, grants, load_team,
    require_member, require_parent, require_worker,
};
use super::worker::pool;
use crate::operation::{
    Audience, Capability, Change, ChangeKind, Cx, Decision, Effect, Exposure, HttpBinding,
    Operation, OperationDef,
};
use crate::platform::internal;

/// The template file format this version writes and reads.
const FORMAT: u32 = 1;
const DESCRIPTION_MAX_CHARS: usize = 2000;
const NOTE_MAX_CHARS: usize = 2000;
/// The org chart is at most 16 levels deep, so a template tree is too (section 8.4).
const MAX_DEPTH: usize = 16;
const MAX_CHILDREN: usize = 20;
const MAX_STANDING: u32 = 20;
const MAX_TOTAL: u32 = 100;
/// The most teams one instantiation creates.
const MAX_TEAMS: usize = 50;
const MAX_FILE_VERSIONS: usize = 200;

/// People write and instantiate templates. A team hires through hire requests (section 9.11),
/// which check the hiring policy, the budget, and that the new team gets no more than its
/// manager has; until they exist, no template write is a team's tool.
const PEOPLE: Exposure = Exposure {
    api: true,
    mcp_remote: true,
    mcp_injected: false,
    cli: true,
};

fn enabled() -> bool {
    true
}

fn inherit() -> ChildProject {
    ChildProject::Inherit
}

/// Which agents a rule of a template reaches. Teams are not named: a template does not know
/// the teams it will be instantiated as.
#[derive(Debug, Clone, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TemplateSelector {
    /// Discipline tags, such as engineering.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disciplines: Option<Vec<String>>,
    /// Roster handles; lead is the team's lead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roles: Option<Vec<String>>,
    /// Issue labels, compared without case.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub labels: Option<Vec<String>>,
    /// Globs relative to the repository root; only with the load mode trigger.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paths: Option<Vec<String>>,
}

impl TemplateSelector {
    fn selector(&self) -> Selector {
        Selector {
            disciplines: self.disciplines.clone(),
            teams: None,
            roles: self.roles.clone(),
            labels: self.labels.clone(),
            paths: self.paths.clone(),
        }
    }
}

/// A rule the team owns from its first run, in the fields of a platform rule.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TemplateRule {
    /// 1 to 60 lowercase letters, digits, and single hyphens, unique in the node.
    pub key: String,
    /// One line of 1 to 200 characters: the rule's title and its line in an index.
    pub description: String,
    /// Who gets the rule. A dimension left out matches everything.
    #[serde(default)]
    pub selector: TemplateSelector,
    /// always, index, or trigger.
    pub load_mode: LoadMode,
    /// False makes the rule switch off broader rules with its key. Defaults to true.
    #[serde(default = "enabled")]
    pub enabled: bool,
    /// The text, at most 32 KiB. Required unless enabled is false.
    #[serde(default)]
    pub body: String,
}

/// One team as a template version states it. A field left out is not stated: instantiation
/// fills it in and lists it among the defaults it applied.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TemplateNode {
    /// The team's display name, 1 to 200 characters.
    pub name: String,
    /// The team's handle in its project. Defaults to one made from the name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slug: Option<String>,
    /// What the team is for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub purpose: Option<String>,
    /// The harness every agent of the team runs on.
    pub harness: Harness,
    /// Pins the harness version.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub harness_version_pin: Option<String>,
    /// The disciplines the team works in, such as engineering.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub disciplines: Vec<String>,
    /// Instructions for the whole team. Markdown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instructions: Option<String>,
    /// What the team may do to its project's repositories. Not stated: none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo_access: Option<RepoAccess>,
    /// The pool the team runs on. Not stated: the project's default pool.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_pool: Option<String>,
    /// The capability groups the team gets beyond the defaults. Not stated: none. staffing
    /// needs child entries.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grants: Option<Vec<TeamGrant>>,
    /// The team's lead.
    pub lead: AgentSpec,
    /// The subagents. Empty makes a one-agent team.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub roster: Vec<AgentSpec>,
    /// Rules the team owns.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<TemplateRule>,
}

/// A new project a node works in, created when the node is instantiated.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TemplateProject {
    /// The project's name.
    pub name: String,
    /// The prefix of its issue keys: 1 to 10 uppercase letters and digits, from a letter.
    pub key: String,
    /// Instructions every team in the project reads. Markdown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instructions: Option<String>,
}

/// A child entry: another template at a pinned version, the teams of it that stand under this
/// one, and the project they work in.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TemplateChild {
    /// The entry's handle, unique in the version.
    pub key: String,
    /// The child template's slug.
    pub template: String,
    /// The child template's pinned version.
    pub version: u32,
    /// How many teams of it an instantiation creates, 0 to 20.
    pub min_standing: u32,
    /// How many teams of it may report to one team, standing and hired on demand together,
    /// 1 to 100 and at least min_standing.
    pub max_total: u32,
    /// inherit (the default): the parent's project; own: the project the child's version
    /// declares.
    #[serde(default = "inherit")]
    pub project: ChildProject,
}

/// A version's content, as create, publish, and the template file state it.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TemplateVersionInput {
    /// The team.
    pub node: TemplateNode,
    /// A new project the team works in. Null: the project it is instantiated into.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<TemplateProject>,
    /// The child entries, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<TemplateChild>,
    /// What changed in this version, at most 2000 characters.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
}

/// One version in a template file.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FileVersion {
    /// The version number, from 1.
    pub version: u32,
    /// What changed in this version.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// The team.
    pub node: TemplateNode,
    /// A new project the team works in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<TemplateProject>,
    /// The child entries, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<TemplateChild>,
}

impl FileVersion {
    /// The content that decides whether two versions are the same: everything but the note.
    fn content(&self) -> Result<Value> {
        Ok(json!({
            "node": serde_json::to_value(&self.node).map_err(internal)?,
            "project": serde_json::to_value(&self.project).map_err(internal)?,
            "children": serde_json::to_value(&self.children).map_err(internal)?,
        }))
    }
}

/// One template in a template file, with the versions the file carries.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FileTemplate {
    /// The template's slug.
    pub slug: String,
    /// The template's name.
    pub name: String,
    /// What the template is for.
    #[serde(default)]
    pub description: String,
    /// Its versions in the file.
    pub versions: Vec<FileVersion>,
}

/// A template at one version.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TemplateRef {
    /// The template's slug.
    pub template: String,
    /// The version.
    pub version: u32,
}

/// A template file: a root version and its whole closure, with secrets, accounts, members,
/// and memory left out. The file is one JSON document, saved as .gremlet-template.json.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TemplateFile {
    /// The file format: 1.
    pub format: u32,
    /// The version the file is about.
    pub root: TemplateRef,
    /// Every template the root's closure reaches, with exactly the versions it reaches.
    pub templates: Vec<FileTemplate>,
}

/// A version of a template, as a template lists it.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct TemplateVersionInfo {
    /// The version number.
    pub version: u32,
    /// What changed in this version.
    pub note: String,
    /// When it was published. Null for a built-in template.
    pub published_at: Option<Timestamp>,
    /// Who published it. Null for a built-in or an imported version.
    pub published_by_member_id: Option<MemberId>,
    /// The active teams instantiated from this version.
    pub team_ids: Vec<TeamId>,
}

/// A team template.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Template {
    /// The template's handle, unique in the organization.
    pub slug: String,
    /// The display name.
    pub name: String,
    /// What the template is for.
    pub description: String,
    /// builtin, imported, or authored. A built-in template is read-only.
    pub source: TemplateSource,
    /// The version instantiation uses unless asked for another.
    pub current_version: u32,
    /// Every version, oldest first.
    pub versions: Vec<TemplateVersionInfo>,
    /// When the template was stored. Null for a built-in template.
    pub created_at: Option<Timestamp>,
    /// When it last changed. Null for a built-in template.
    pub updated_at: Option<Timestamp>,
    /// When it was archived. An archived template is not instantiated.
    pub archived_at: Option<Timestamp>,
}

/// A child entry as a version shows it.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct ChildEntry {
    /// The entry's handle.
    pub key: String,
    /// The child template's slug.
    pub template: String,
    /// The pinned version.
    pub version: u32,
    /// The newest version of the child template: a newer one exists when it is greater.
    pub latest_version: u32,
    /// How many teams of it an instantiation creates.
    pub min_standing: u32,
    /// How many teams of it may report to one team.
    pub max_total: u32,
    /// inherit or own.
    pub project: ChildProject,
}

/// One version's content.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct TemplateVersion {
    /// The version number.
    pub version: u32,
    /// What changed in this version.
    pub note: String,
    /// The team.
    pub node: TemplateNode,
    /// A new project the team works in. Null: the project it is instantiated into.
    pub project: Option<TemplateProject>,
    /// The child entries, in order.
    pub children: Vec<ChildEntry>,
}

/// A template with one version's content.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct TemplateDetail {
    /// The template.
    #[serde(flatten)]
    pub template: Template,
    /// The version asked for, or the current one.
    pub version: TemplateVersion,
}

/// A value Gremlet fills in for a field the template does not state.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct AppliedDefault {
    /// The team it applies to: its path in the tree.
    pub path: String,
    /// The field, such as repo_access or lead.model.
    pub field: String,
    /// The value. Null: the harness's own.
    pub value: Value,
    /// Why this value.
    pub reason: String,
}

/// A project a preview places a team in.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct PreviewProject {
    /// The project's identifier. Null for a project the instantiation creates.
    pub id: Option<ProjectId>,
    /// The prefix of its issue keys.
    pub key: String,
    /// Its name.
    pub name: String,
    /// True for a project the instantiation creates.
    pub new: bool,
}

/// An agent of a team in a preview.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct PreviewAgent {
    /// lead or subagent.
    pub kind: AgentKind,
    /// The display name.
    pub name: String,
    /// The handle in the team.
    pub handle: String,
    /// What the agent is for.
    pub role_description: String,
    /// The model. Null: the harness's own.
    pub model: Option<String>,
    /// The reasoning effort. Null: the harness's own.
    pub effort: Option<String>,
}

/// A team an instantiation creates.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct PreviewTeam {
    /// The chain of team slugs from the root, joined by slashes.
    pub path: String,
    /// The path of the team it reports to. Null for the root.
    pub parent_path: Option<String>,
    /// The template's slug.
    pub template: String,
    /// The template's version.
    pub version: u32,
    /// The child entry of the parent's template it fills. Null for the root.
    pub child_key: Option<String>,
    /// The display name.
    pub name: String,
    /// The handle in its project.
    pub slug: String,
    /// The project key, a slash, and the slug.
    pub key: String,
    /// The project it works in.
    pub project: PreviewProject,
    /// The harness.
    pub harness: Harness,
    /// What it may do to the project's repositories.
    pub repo_access: RepoAccess,
    /// The worker it runs on, if one is named.
    pub target_worker_id: Option<WorkerId>,
    /// The pool it runs on. Null with no worker: the project's default pool.
    pub target_pool: Option<String>,
    /// The member whose accounts pay for its runs.
    pub responsible_member_id: MemberId,
    /// The member a root team reports to. Null for a team that reports to a team.
    pub reports_to_member_id: Option<MemberId>,
    /// The team a root team reports to. Null otherwise.
    pub parent_team_id: Option<TeamId>,
    /// The capability groups it gets.
    pub grants: Vec<TeamGrant>,
    /// The lead first, then the roster.
    pub agents: Vec<PreviewAgent>,
    /// The keys of the rules it owns.
    pub rules: Vec<String>,
    /// Its child entries, with their count ranges and projects.
    pub children: Vec<TemplateChild>,
}

/// What an instantiation would create, and the defaults it would apply.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct InstantiatePreview {
    /// A hash of everything below: template.instantiate refuses when it differs.
    pub hash: String,
    /// The template's slug.
    pub template: String,
    /// The version.
    pub version: u32,
    /// The teams in the order they are created: every parent before its children.
    pub teams: Vec<PreviewTeam>,
    /// The projects the instantiation creates.
    pub projects: Vec<TemplateProject>,
    /// Every value filled in for a field the templates do not state.
    pub defaults: Vec<AppliedDefault>,
}

fn hash_of(value: &impl Serialize) -> Result<String> {
    let bytes = serde_json::to_vec(value).map_err(internal)?;
    Ok(Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

fn sealed(mut preview: InstantiatePreview) -> Result<InstantiatePreview> {
    preview.hash = String::new();
    preview.hash = hash_of(&preview)?;
    Ok(preview)
}

fn version_number(version: u32) -> Result<i32> {
    i32::try_from(version).map_err(|_| Error::invalid_input("version is out of range"))
}

fn stored_number(version: i32) -> Result<u32> {
    u32::try_from(version).map_err(internal)
}

/// The built-in templates. A shipped version never changes: a change is a new version.
fn builtins() -> Vec<FileTemplate> {
    let development = |slug: &str, harness: &str, label: &str, lead: &str, model: &str| {
        json!({
            "slug": slug,
            "name": format!("Development on {label}"),
            "description": format!("A development team of one lead on {label}, with write access to the project's repositories. It runs on a personal worker signed in to {label} with nothing else configured."),
            "versions": [{
                "version": 1,
                "node": {
                    "name": "Development",
                    "purpose": "Builds what its issues ask for in the project's repositories and delivers it as a pushed branch or a pull request.",
                    "harness": harness,
                    "disciplines": ["engineering"],
                    "repo_access": "write",
                    "grants": [],
                    "lead": {
                        "name": lead,
                        "role_description": "Leads the development team: plans each issue, writes and checks the code, and delivers it.",
                        "model": model,
                        "effort": "low"
                    }
                }
            }]
        })
    };
    let all = [
        development(
            "development-claude-code",
            "claude_code",
            "Claude Code",
            "Pip",
            "haiku",
        ),
        development("development-codex", "codex", "Codex", "Nib", "gpt-6-luna"),
        development(
            "development-oh-my-pi",
            "oh_my_pi",
            "oh-my-pi",
            "Tock",
            "openai-codex/gpt-6-luna",
        ),
        json!({
            "slug": "gremlet",
            "name": "Management over development",
            "description": "A management team on Claude Code with the staffing grant, over a standing development team on oh-my-pi in the same project. The management team has no repository access.",
            "versions": [{
                "version": 1,
                "node": {
                    "name": "Management",
                    "purpose": "Turns the project's goals into issues for the development team, follows them, and reviews what it delivers.",
                    "harness": "claude_code",
                    "disciplines": ["management"],
                    "repo_access": "none",
                    "grants": [{"capability": "staffing"}],
                    "lead": {
                        "name": "Gaffer",
                        "role_description": "Leads the management team: plans the work, files and follows issues, and reviews deliverables.",
                        "model": "haiku",
                        "effort": "low"
                    }
                },
                "children": [{
                    "key": "development",
                    "template": "development-oh-my-pi",
                    "version": 1,
                    "min_standing": 1,
                    "max_total": 3
                }]
            }]
        }),
    ];
    all.into_iter()
        .map(|value| serde_json::from_value(value).expect("the built-in templates parse"))
        .collect()
}

fn builtin(slug: &str) -> Option<FileTemplate> {
    builtins().into_iter().find(|t| t.slug == slug)
}

/// Checks a version's content without the database, as publishing and import do.
fn check_version(version: &FileVersion) -> Result<()> {
    let node = &version.node;
    let name = required("node.name", &node.name, NAME_MAX_CHARS)?;
    match node.slug.as_deref() {
        Some(slug) => {
            check_slug("node.slug", slug)?;
        }
        None => {
            check_slug("node.slug", &slugify(name)).map_err(|_| {
                Error::invalid_input("node.name has no letters or digits to make a slug from")
            })?;
        }
    }
    optional("node.purpose", node.purpose.as_deref(), PURPOSE_MAX_CHARS)?;
    optional(
        "node.instructions",
        node.instructions.as_deref(),
        INSTRUCTIONS_MAX_CHARS,
    )?;
    if let Some(pin) = node.harness_version_pin.as_deref() {
        required("node.harness_version_pin", pin, 100)?;
    }
    disciplines(node.disciplines.clone())?;
    pool(node.target_pool.as_deref())?;
    let granted = grants(node.grants.clone().unwrap_or_default())?;
    if granted
        .iter()
        .any(|(capability, _)| capability == "staffing")
        && version.children.is_empty()
    {
        return Err(Error::invalid_input(
            "node.grants: staffing is only for a version with child entries",
        ));
    }
    let access = node.repo_access.unwrap_or(RepoAccess::None);
    let mut handles = BTreeSet::new();
    let lead = check_spec(&node.lead, node.harness, access, AgentKind::Lead)
        .map_err(|error| Error::invalid_input(format!("node.lead: {}", error.message)))?;
    handles.insert(lead.handle);
    for agent in &node.roster {
        let checked = check_spec(agent, node.harness, access, AgentKind::Subagent)
            .map_err(|error| Error::invalid_input(format!("node.roster: {}", error.message)))?;
        if !handles.insert(checked.handle.clone()) {
            return Err(Error::invalid_input(format!(
                "node.roster: two agents have the handle {}",
                checked.handle
            )));
        }
    }
    let mut keys = BTreeSet::new();
    for rule in &node.rules {
        let key = check_slug("rule key", &rule.key)?;
        if !keys.insert(key.to_owned()) {
            return Err(Error::invalid_input(format!(
                "node.rules: two rules have the key {key}"
            )));
        }
        check_description(&rule.description)
            .map_err(|error| Error::invalid_input(format!("rule {key}: {}", error.message)))?;
        rule.selector
            .selector()
            .check(rule.load_mode)
            .map_err(|error| Error::invalid_input(format!("rule {key}: selector: {error}")))?;
        if rule.enabled && rule.body.trim().is_empty() {
            return Err(Error::invalid_input(format!(
                "rule {key}: body is required unless the rule switches broader rules off"
            )));
        }
        if rule.body.len() > BODY_LIMIT_BYTES {
            return Err(Error::invalid_input(format!(
                "rule {key}: body must be at most {BODY_LIMIT_BYTES} bytes"
            )));
        }
    }
    if let Some(project) = &version.project {
        required("project.name", &project.name, NAME_MAX_CHARS)?;
        project_key(&project.key)?;
        optional(
            "project.instructions",
            project.instructions.as_deref(),
            INSTRUCTIONS_MAX_CHARS,
        )?;
    }
    if version.children.len() > MAX_CHILDREN {
        return Err(Error::invalid_input(format!(
            "children: at most {MAX_CHILDREN} entries"
        )));
    }
    let mut entries = BTreeSet::new();
    for child in &version.children {
        let key = check_slug("child key", &child.key)?;
        if !entries.insert(key.to_owned()) {
            return Err(Error::invalid_input(format!(
                "children: two entries have the key {key}"
            )));
        }
        check_slug("child template", &child.template)?;
        version_number(child.version)?;
        if child.version == 0
            || child.max_total == 0
            || child.max_total > MAX_TOTAL
            || child.min_standing > MAX_STANDING
            || child.min_standing > child.max_total
        {
            return Err(Error::invalid_input(format!(
                "child {key}: version is from 1, min_standing 0 to {MAX_STANDING}, and max_total 1 to {MAX_TOTAL} and at least min_standing"
            )));
        }
    }
    optional("note", Some(&version.note), NOTE_MAX_CHARS)?;
    Ok(())
}

/// A template at one version, wherever it was found.
#[derive(Debug, Clone)]
struct Resolved {
    slug: String,
    name: String,
    description: String,
    source: TemplateSource,
    version: FileVersion,
}

impl Resolved {
    fn reference(&self) -> TemplateRef {
        TemplateRef {
            template: self.slug.clone(),
            version: self.version.version,
        }
    }
}

/// A stored version: the template's row, the version's identifier, and its content.
async fn stored(
    cx: &mut Cx,
    slug: &str,
    version: u32,
) -> Result<Option<(TemplateRow, Uuid, FileVersion)>> {
    let Some(row) = cx
        .tenant()
        .get_template(slug, false)
        .await
        .map_err(internal)?
    else {
        return Ok(None);
    };
    let Some(stored) = cx
        .tenant()
        .get_template_version(row.id, version_number(version)?)
        .await
        .map_err(internal)?
    else {
        return Ok(None);
    };
    let children = cx
        .tenant()
        .template_children(stored.id)
        .await
        .map_err(internal)?
        .into_iter()
        .map(|child| {
            Ok(TemplateChild {
                key: child.key,
                template: child.child_slug,
                version: stored_number(child.child_version)?,
                min_standing: stored_number(child.min_standing)?,
                max_total: stored_number(child.max_total)?,
                project: child.project.parse().map_err(internal)?,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    let content = FileVersion {
        version,
        note: stored.note,
        node: serde_json::from_value(stored.node).map_err(internal)?,
        project: stored
            .project
            .map(serde_json::from_value)
            .transpose()
            .map_err(internal)?,
        children,
    };
    Ok(Some((row, stored.id, content)))
}

/// Finds a template version: in the file when one is given, which must hold the whole
/// closure, and otherwise among the built-in and the organization's templates.
async fn resolve(
    cx: &mut Cx,
    file: Option<&TemplateFile>,
    slug: &str,
    version: u32,
) -> Result<Resolved> {
    if let Some(file) = file {
        let template = file.templates.iter().find(|t| t.slug == slug);
        let found = template.and_then(|t| t.versions.iter().find(|v| v.version == version));
        let (Some(template), Some(found)) = (template, found) else {
            return Err(Error::invalid_input(format!(
                "the file's closure is incomplete: {slug} version {version} is referenced and is not in the file"
            )));
        };
        return Ok(Resolved {
            slug: slug.to_owned(),
            name: template.name.clone(),
            description: template.description.clone(),
            source: TemplateSource::Imported,
            version: found.clone(),
        });
    }
    if let Some(template) = builtin(slug) {
        let found = template
            .versions
            .iter()
            .find(|v| v.version == version)
            .cloned()
            .ok_or_else(|| {
                Error::not_found(format!(
                    "the built-in template {slug} has no version {version}"
                ))
            })?;
        return Ok(Resolved {
            slug: template.slug,
            name: template.name,
            description: template.description,
            source: TemplateSource::Builtin,
            version: found,
        });
    }
    let (row, _, found) = stored(cx, slug, version).await?.ok_or_else(|| {
        Error::not_found(format!("there is no template {slug} at version {version}"))
    })?;
    Ok(Resolved {
        slug: row.slug,
        name: row.name,
        description: row.description,
        source: row.source.parse().map_err(internal)?,
        version: found,
    })
}

/// A version and every version it reaches, each once, children before their parents and the
/// root last. Refuses a cycle and a tree deeper than the org chart may be.
async fn closure(
    cx: &mut Cx,
    file: Option<&TemplateFile>,
    root: &TemplateRef,
) -> Result<Vec<Resolved>> {
    let mut found: BTreeMap<TemplateRef, Resolved> = BTreeMap::new();
    let mut done: BTreeSet<TemplateRef> = BTreeSet::new();
    let mut order = Vec::new();
    let first = resolve(cx, file, &root.template, root.version).await?;
    found.insert(root.clone(), first);
    let mut stack: Vec<(TemplateRef, usize)> = vec![(root.clone(), 0)];
    while let Some((current, next)) = stack.last().cloned() {
        let children = &found[&current].version.children;
        let Some(child) = children.get(next) else {
            stack.pop();
            if done.insert(current.clone()) {
                order.push(found[&current].clone());
            }
            continue;
        };
        let reference = TemplateRef {
            template: child.template.clone(),
            version: child.version,
        };
        if let Some(last) = stack.last_mut() {
            last.1 += 1;
        }
        if stack.iter().any(|(on_path, _)| *on_path == reference) {
            return Err(Error::conflict(format!(
                "{} version {} contains itself through {} version {}: a template tree has no cycles",
                reference.template, reference.version, current.template, current.version
            )));
        }
        if done.contains(&reference) {
            continue;
        }
        if stack.len() >= MAX_DEPTH {
            return Err(Error::invalid_input(format!(
                "the template tree is deeper than the org chart's {MAX_DEPTH} levels"
            )));
        }
        if !found.contains_key(&reference) {
            let resolved = resolve(cx, file, &reference.template, reference.version).await?;
            found.insert(reference.clone(), resolved);
        }
        stack.push((reference, 0));
    }
    Ok(order)
}

/// Stores the built-in templates in the organization, once, so teams and versions can point
/// at them. Each built-in's children are built-ins earlier in the list.
async fn store_builtins(cx: &mut Cx) -> Result<()> {
    for template in builtins() {
        let newest = template
            .versions
            .iter()
            .map(|v| v.version)
            .max()
            .unwrap_or(1);
        cx.tenant()
            .insert_template(&NewTemplate {
                id: Uuid::now_v7(),
                slug: &template.slug,
                name: &template.name,
                description: &template.description,
                source: TemplateSource::Builtin.as_str(),
                current_version: version_number(newest)?,
                created_by_member_id: None,
            })
            .await
            .map_err(internal)?;
        let row = cx
            .tenant()
            .get_template(&template.slug, false)
            .await
            .map_err(internal)?
            .ok_or_else(|| Error::internal("a built-in template just stored is missing"))?;
        if row.source != TemplateSource::Builtin.as_str() {
            return Err(Error::internal(format!(
                "the organization has a template with the built-in slug {}",
                row.slug
            )));
        }
        for version in &template.versions {
            if cx
                .tenant()
                .get_template_version(row.id, version_number(version.version)?)
                .await
                .map_err(internal)?
                .is_none()
            {
                insert_version(cx, row.id, version, None).await?;
            }
        }
        if row.current_version < version_number(newest)? {
            cx.tenant()
                .set_template_version(row.id, version_number(newest)?)
                .await
                .map_err(internal)?;
        }
    }
    Ok(())
}

/// Stores a version and its child entries. Every child must already be stored.
async fn insert_version(
    cx: &mut Cx,
    template_id: Uuid,
    version: &FileVersion,
    publisher: Option<MemberId>,
) -> Result<()> {
    let id = Uuid::now_v7();
    let node = serde_json::to_value(&version.node).map_err(internal)?;
    let project = version
        .project
        .as_ref()
        .map(serde_json::to_value)
        .transpose()
        .map_err(internal)?;
    let mut children = Vec::new();
    for child in &version.children {
        let (row, child_version_id, content) = stored(cx, &child.template, child.version)
            .await?
            .ok_or_else(|| {
                Error::not_found(format!(
                    "child {}: there is no template {} at version {}",
                    child.key, child.template, child.version
                ))
            })?;
        if child.project == ChildProject::Own && content.project.is_none() {
            return Err(Error::invalid_input(format!(
                "child {}: project own needs a child version that declares a project",
                child.key
            )));
        }
        children.push((row.id, child_version_id));
    }
    cx.tenant()
        .insert_template_version(&NewTemplateVersion {
            id,
            template_id,
            version: version_number(version.version)?,
            node: &node,
            project: project.as_ref(),
            note: &version.note,
            published_by_member_id: publisher.map(MemberId::uuid),
        })
        .await
        .map_err(|error| match unique_violation(&error) {
            Some("team_template_version_template_id_version_key") => Error::conflict(format!(
                "version {} of this template was just published; try again",
                version.version
            )),
            _ => internal(error),
        })?;
    for (position, (child, (child_template_id, child_version_id))) in
        version.children.iter().zip(children).enumerate()
    {
        cx.tenant()
            .insert_template_child(&NewTemplateChild {
                id: Uuid::now_v7(),
                parent_version_id: id,
                key: &child.key,
                position: i32::try_from(position).map_err(internal)?,
                child_template_id,
                child_version_id,
                min_standing: version_number(child.min_standing)?,
                max_total: version_number(child.max_total)?,
                project: child.project.as_str(),
            })
            .await
            .map_err(|error| match template_tree_violation(&error) {
                Some(message) => Error::conflict(message),
                None => internal(error),
            })?;
    }
    Ok(())
}

/// Stores a version of an organization's template, first storing the built-ins when a child
/// entry points at one.
async fn publish_version(
    cx: &mut Cx,
    template_id: Uuid,
    version: &FileVersion,
    publisher: Option<MemberId>,
) -> Result<()> {
    if version
        .children
        .iter()
        .any(|child| builtin(&child.template).is_some())
    {
        store_builtins(cx).await?;
    }
    insert_version(cx, template_id, version, publisher).await
}

fn version_info(row: &TemplateVersionSummaryRow) -> Result<TemplateVersionInfo> {
    Ok(TemplateVersionInfo {
        version: stored_number(row.version)?,
        note: row.note.clone(),
        published_at: Some(row.published_at.into()),
        published_by_member_id: row.published_by_member_id.map(MemberId::from_uuid),
        team_ids: row
            .team_ids
            .iter()
            .copied()
            .map(TeamId::from_uuid)
            .collect(),
    })
}

/// The organization's templates and the built-in ones, by slug, built-ins last.
async fn load_templates(cx: &mut Cx, include_archived: bool) -> Result<Vec<Template>> {
    let rows = cx.tenant().list_templates(true).await.map_err(internal)?;
    let ids: Vec<Uuid> = rows.iter().map(|row| row.id).collect();
    let mut versions: BTreeMap<Uuid, Vec<TemplateVersionSummaryRow>> = BTreeMap::new();
    for summary in cx
        .tenant()
        .template_versions(&ids)
        .await
        .map_err(internal)?
    {
        versions
            .entry(summary.template_id)
            .or_default()
            .push(summary);
    }
    let mut stored_builtins = BTreeMap::new();
    let mut templates = Vec::new();
    for row in rows {
        let summaries = versions.remove(&row.id).unwrap_or_default();
        if row.source == TemplateSource::Builtin.as_str() {
            stored_builtins.insert(row.slug.clone(), (row, summaries));
            continue;
        }
        if row.archived_at.is_some() && !include_archived {
            continue;
        }
        templates.push(Template {
            current_version: stored_number(row.current_version)?,
            versions: summaries.iter().map(version_info).collect::<Result<_>>()?,
            slug: row.slug,
            name: row.name,
            description: row.description,
            source: row.source.parse().map_err(internal)?,
            created_at: Some(row.created_at.into()),
            updated_at: Some(row.updated_at.into()),
            archived_at: row.archived_at.map(Into::into),
        });
    }
    for template in builtins() {
        let stored = stored_builtins.remove(&template.slug);
        let archived_at = stored
            .as_ref()
            .and_then(|(row, _)| row.archived_at)
            .map(Into::into);
        if archived_at.is_some() && !include_archived {
            continue;
        }
        let versions = template
            .versions
            .iter()
            .map(|version| {
                let teams = stored
                    .as_ref()
                    .and_then(|(_, summaries)| {
                        summaries
                            .iter()
                            .find(|s| s.version == i32::try_from(version.version).unwrap_or(0))
                    })
                    .map(|s| s.team_ids.iter().copied().map(TeamId::from_uuid).collect())
                    .unwrap_or_default();
                TemplateVersionInfo {
                    version: version.version,
                    note: version.note.clone(),
                    published_at: None,
                    published_by_member_id: None,
                    team_ids: teams,
                }
            })
            .collect();
        templates.push(Template {
            slug: template.slug,
            name: template.name,
            description: template.description,
            source: TemplateSource::Builtin,
            current_version: template
                .versions
                .iter()
                .map(|v| v.version)
                .max()
                .unwrap_or(1),
            versions,
            created_at: None,
            updated_at: None,
            archived_at,
        });
    }
    Ok(templates)
}

async fn load_template(cx: &mut Cx, slug: &str) -> Result<Template> {
    load_templates(cx, true)
        .await?
        .into_iter()
        .find(|t| t.slug == slug)
        .ok_or_else(|| Error::not_found(format!("there is no template {slug}")))
}

async fn detail(cx: &mut Cx, slug: &str, version: Option<u32>) -> Result<TemplateDetail> {
    let template = load_template(cx, slug).await?;
    let version = version.unwrap_or(template.current_version);
    let resolved = resolve(cx, None, slug, version).await?;
    let slugs: Vec<String> = resolved
        .version
        .children
        .iter()
        .map(|c| c.template.clone())
        .collect();
    let mut latest: BTreeMap<String, u32> = BTreeMap::new();
    for (slug, version) in cx
        .tenant()
        .latest_template_versions(&slugs)
        .await
        .map_err(internal)?
    {
        latest.insert(slug, stored_number(version)?);
    }
    for slug in &slugs {
        if let Some(template) = builtin(slug) {
            let newest = template
                .versions
                .iter()
                .map(|v| v.version)
                .max()
                .unwrap_or(1);
            latest.insert(slug.clone(), newest);
        }
    }
    let children = resolved
        .version
        .children
        .into_iter()
        .map(|child| ChildEntry {
            latest_version: latest
                .get(&child.template)
                .copied()
                .unwrap_or(child.version)
                .max(child.version),
            key: child.key,
            template: child.template,
            version: child.version,
            min_standing: child.min_standing,
            max_total: child.max_total,
            project: child.project,
        })
        .collect();
    Ok(TemplateDetail {
        template,
        version: TemplateVersion {
            version,
            note: resolved.version.note,
            node: resolved.version.node,
            project: resolved.version.project,
            children,
        },
    })
}

fn changed(cx: &mut Cx, id: Uuid, kind: ChangeKind, template: &TemplateDetail) -> Result<()> {
    cx.changed(Change::new(
        "team_template",
        id,
        kind,
        format!("{} {}", template.template.slug, template.template.name),
        template,
        Audience::organization(),
    )?);
    Ok(())
}

fn refuse_builtin(slug: &str) -> Result<()> {
    if builtin(slug).is_some() {
        return Err(Error::conflict(format!(
            "{slug} is a built-in template, which cannot be changed; save it under another slug"
        )));
    }
    Ok(())
}

/// Locks an organization's template for a change: a built-in one is refused.
async fn lock_template(cx: &mut Cx, slug: &str) -> Result<TemplateRow> {
    refuse_builtin(slug)?;
    cx.tenant()
        .get_template(slug, true)
        .await
        .map_err(internal)?
        .ok_or_else(|| Error::not_found(format!("there is no template {slug}")))
}

/// Publishes the next version of a template, or creates it with that first version.
async fn publish(
    cx: &mut Cx,
    slug: &str,
    created: Option<(&str, &str, TemplateSource)>,
    input: TemplateVersionInput,
) -> Result<TemplateDetail> {
    let slug = check_slug("template", slug)?.to_owned();
    refuse_builtin(&slug)?;
    let publisher = member_of(cx);
    let (id, number, kind) = match created {
        Some((name, description, source)) => {
            let name = required("name", name, NAME_MAX_CHARS)?;
            let description = optional("description", Some(description), DESCRIPTION_MAX_CHARS)?;
            let id = Uuid::now_v7();
            let inserted = cx
                .tenant()
                .insert_template(&NewTemplate {
                    id,
                    slug: &slug,
                    name,
                    description,
                    source: source.as_str(),
                    current_version: 1,
                    created_by_member_id: Some(publisher.uuid()),
                })
                .await
                .map_err(internal)?;
            if !inserted {
                return Err(Error::conflict(format!(
                    "the organization already has a template {slug}; publish a version of it"
                )));
            }
            (id, 1, ChangeKind::Created)
        }
        None => {
            let row = lock_template(cx, &slug).await?;
            let newest = cx
                .tenant()
                .template_versions(&[row.id])
                .await
                .map_err(internal)?
                .iter()
                .map(|v| v.version)
                .max()
                .unwrap_or(0);
            (row.id, stored_number(newest)? + 1, ChangeKind::Updated)
        }
    };
    let version = FileVersion {
        version: number,
        note: input.note.trim().to_owned(),
        node: input.node,
        project: input.project,
        children: input.children,
    };
    check_version(&version)?;
    closure_of_new(cx, &slug, &version).await?;
    publish_version(cx, id, &version, Some(publisher)).await?;
    cx.tenant()
        .set_template_version(id, version_number(number)?)
        .await
        .map_err(internal)?;
    let detail = detail(cx, &slug, Some(number)).await?;
    changed(cx, id, kind, &detail)?;
    Ok(detail)
}

/// Checks that a version about to be published resolves: every child exists, the tree has no
/// cycle, and it is no deeper than the org chart.
async fn closure_of_new(cx: &mut Cx, slug: &str, version: &FileVersion) -> Result<()> {
    for child in &version.children {
        let reference = TemplateRef {
            template: child.template.clone(),
            version: child.version,
        };
        let below = closure(cx, None, &reference).await?;
        if below.iter().any(|r| r.slug == slug) {
            return Err(Error::conflict(format!(
                "child {} reaches {slug} again: a template cannot contain itself, directly or through others",
                child.key
            )));
        }
        if child.project == ChildProject::Own
            && below
                .last()
                .is_some_and(|resolved| resolved.version.project.is_none())
        {
            return Err(Error::invalid_input(format!(
                "child {}: project own needs a child version that declares a project",
                child.key
            )));
        }
        if depth(&below, &reference) + 1 > MAX_DEPTH {
            return Err(Error::invalid_input(format!(
                "the template tree is deeper than the org chart's {MAX_DEPTH} levels"
            )));
        }
    }
    Ok(())
}

fn depth(resolved: &[Resolved], root: &TemplateRef) -> usize {
    let mut deepest = BTreeMap::new();
    for item in resolved {
        let below = item
            .version
            .children
            .iter()
            .filter_map(|c| {
                deepest
                    .get(&TemplateRef {
                        template: c.template.clone(),
                        version: c.version,
                    })
                    .copied()
            })
            .max()
            .unwrap_or(0);
        deepest.insert(item.reference(), below + 1);
    }
    deepest.get(root).copied().unwrap_or(1)
}

/// The defaults Gremlet applies to a node's agents, repository access, and grants.
fn node_defaults(path: &str, node: &TemplateNode, out: &mut Vec<AppliedDefault>) {
    let mut push = |field: String, value: Value, reason: &str| {
        out.push(AppliedDefault {
            path: path.to_owned(),
            field,
            value,
            reason: reason.to_owned(),
        });
    };
    if node.repo_access.is_none() {
        push(
            "repo_access".into(),
            json!("none"),
            "a team has no repository access unless its template states it",
        );
    }
    if node.grants.is_none() {
        push(
            "grants".into(),
            json!([]),
            "no capability groups beyond those every team has",
        );
    }
    let agents =
        std::iter::once(("lead".to_owned(), &node.lead)).chain(node.roster.iter().map(|a| {
            (
                format!(
                    "roster.{}",
                    a.handle.clone().unwrap_or_else(|| slugify(&a.name))
                ),
                a,
            )
        }));
    for (label, agent) in agents {
        if agent.model.is_none() {
            push(
                format!("{label}.model"),
                Value::Null,
                "the harness's own model",
            );
        }
        if agent.effort.is_none() {
            push(
                format!("{label}.effort"),
                Value::Null,
                "the harness's own reasoning effort",
            );
        }
        if agent.tools.is_none() {
            push(
                format!("{label}.tools"),
                Value::Null,
                "the tools of the team's harness",
            );
        }
    }
}

fn preview_agents(node: &TemplateNode) -> Vec<PreviewAgent> {
    let lead = PreviewAgent {
        kind: AgentKind::Lead,
        name: node.lead.name.trim().to_owned(),
        handle: node
            .lead
            .handle
            .clone()
            .unwrap_or_else(|| "lead".to_owned()),
        role_description: node.lead.role_description.clone().unwrap_or_default(),
        model: node.lead.model.clone(),
        effort: node.lead.effort.clone(),
    };
    std::iter::once(lead)
        .chain(node.roster.iter().map(|agent| PreviewAgent {
            kind: AgentKind::Subagent,
            name: agent.name.trim().to_owned(),
            handle: agent.handle.clone().unwrap_or_else(|| slugify(&agent.name)),
            role_description: agent.role_description.clone().unwrap_or_default(),
            model: agent.model.clone(),
            effort: agent.effort.clone(),
        }))
        .collect()
}

fn effective_grants(node: &TemplateNode) -> Vec<TeamGrant> {
    node.grants
        .clone()
        .unwrap_or_default()
        .into_iter()
        .map(|grant| TeamGrant {
            scope: String::new(),
            ..grant
        })
        .collect()
}

/// Where and how a template is instantiated.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TemplateInstantiatePreviewInput {
    /// The template's slug.
    pub template: String,
    /// The version. Defaults to the current one.
    pub version: Option<u32>,
    /// The project the root team works in. Leave it out when the root version declares a
    /// project of its own.
    pub project_id: Option<ProjectId>,
    /// The team the root team reports to, in any project. Not with reports_to_member_id.
    pub parent_team_id: Option<TeamId>,
    /// The member the root team reports to. Defaults to the caller.
    pub reports_to_member_id: Option<MemberId>,
    /// The root team's name. Defaults to the template's.
    pub name: Option<String>,
    /// The root team's slug. Defaults to the template's, or one made from the name.
    pub slug: Option<String>,
    /// The member whose accounts pay for the teams' runs. Defaults to the caller.
    pub responsible_member_id: Option<MemberId>,
    /// Runs every team created on this worker. Not with target_pool.
    pub target_worker_id: Option<WorkerId>,
    /// Runs every team created on this pool. Not with target_worker_id.
    pub target_pool: Option<String>,
}

/// An instantiation as its preview showed it.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TemplateInstantiateInput {
    /// The template's slug.
    pub template: String,
    /// The version. Defaults to the current one.
    pub version: Option<u32>,
    /// The project the root team works in.
    pub project_id: Option<ProjectId>,
    /// The team the root team reports to.
    pub parent_team_id: Option<TeamId>,
    /// The member the root team reports to.
    pub reports_to_member_id: Option<MemberId>,
    /// The root team's name.
    pub name: Option<String>,
    /// The root team's slug.
    pub slug: Option<String>,
    /// The member whose accounts pay for the teams' runs.
    pub responsible_member_id: Option<MemberId>,
    /// Runs every team created on this worker.
    pub target_worker_id: Option<WorkerId>,
    /// Runs every team created on this pool.
    pub target_pool: Option<String>,
    /// The hash of the preview that was shown.
    pub preview_hash: String,
}

impl TemplateInstantiateInput {
    fn placement(&self) -> TemplateInstantiatePreviewInput {
        TemplateInstantiatePreviewInput {
            template: self.template.clone(),
            version: self.version,
            project_id: self.project_id,
            parent_team_id: self.parent_team_id,
            reports_to_member_id: self.reports_to_member_id,
            name: self.name.clone(),
            slug: self.slug.clone(),
            responsible_member_id: self.responsible_member_id,
            target_worker_id: self.target_worker_id,
            target_pool: self.target_pool.clone(),
        }
    }
}

/// A preview and what applying it needs that the preview does not show.
pub(crate) struct Plan {
    pub(crate) preview: InstantiatePreview,
    /// For each team: the node it is made from, and the index of the project it lands in
    /// among the preview's new projects.
    pub(crate) teams: Vec<(TemplateNode, Option<usize>)>,
    closure: Vec<Resolved>,
}

/// The name a template version's root team takes when nothing overrides it: the name a hire of
/// it is numbered from.
pub(crate) async fn root_name(cx: &mut Cx, template: &str, version: u32) -> Result<Option<String>> {
    Ok(stored(cx, template, version)
        .await?
        .map(|(_, _, content)| content.node.name))
}

/// The child entry `key` of a template version: its stored identifier and what it lists.
pub(crate) async fn child_entry(
    cx: &mut Cx,
    template: &str,
    version: u32,
    key: &str,
) -> Result<Option<(Uuid, TemplateChild)>> {
    let Some((_, version_id, content)) = stored(cx, template, version).await? else {
        return Ok(None);
    };
    let Some(child) = content.children.into_iter().find(|child| child.key == key) else {
        return Ok(None);
    };
    let id = cx
        .tenant()
        .template_children(version_id)
        .await
        .map_err(internal)?
        .into_iter()
        .find(|row| row.key == key)
        .map(|row| row.id)
        .ok_or_else(|| Error::internal("a child entry has no stored row"))?;
    Ok(Some((id, child)))
}

/// The stored identifier of a template version.
pub(crate) async fn version_id(cx: &mut Cx, template: &str, version: u32) -> Result<Uuid> {
    stored(cx, template, version)
        .await?
        .map(|(_, id, _)| id)
        .ok_or_else(|| Error::not_found(format!("there is no version {version} of {template}")))
}

pub(crate) async fn plan(cx: &mut Cx, input: &TemplateInstantiatePreviewInput) -> Result<Plan> {
    let slug = check_slug("template", &input.template)?.to_owned();
    let template = load_template(cx, &slug).await?;
    if template.archived_at.is_some() {
        return Err(Error::conflict(format!(
            "the template {slug} is archived; restore it first"
        )));
    }
    let root = TemplateRef {
        template: slug.clone(),
        version: input.version.unwrap_or(template.current_version),
    };
    let closure = closure(cx, None, &root).await?;
    let by_ref: BTreeMap<TemplateRef, Resolved> =
        closure.iter().map(|r| (r.reference(), r.clone())).collect();
    let root_resolved = by_ref[&root].clone();
    if input.parent_team_id.is_some() && input.reports_to_member_id.is_some() {
        return Err(Error::invalid_input(
            "a team reports to a team or to a member, not both",
        ));
    }
    let target_pool = pool(input.target_pool.as_deref())?.map(str::to_owned);
    if input.target_worker_id.is_some() && target_pool.is_some() {
        return Err(Error::invalid_input(
            "teams run on a worker or on a pool, not both",
        ));
    }
    if let Some(worker) = input.target_worker_id {
        require_worker(cx, worker).await?;
    }
    if let Some(parent) = input.parent_team_id {
        require_parent(cx, parent).await?;
    }
    let caller = member_of(cx);
    let mut defaults = Vec::new();
    let root_path_seed = input
        .slug
        .clone()
        .or_else(|| root_resolved.version.node.slug.clone())
        .unwrap_or_else(|| {
            slugify(
                input
                    .name
                    .as_deref()
                    .unwrap_or(&root_resolved.version.node.name),
            )
        });
    let reports_to = match input.parent_team_id {
        Some(_) => None,
        None => {
            let member = input.reports_to_member_id.unwrap_or(caller);
            require_member(cx, "reports_to_member_id", member).await?;
            Some(member)
        }
    };
    let responsible = match input.responsible_member_id {
        Some(member) => {
            require_member(cx, "responsible_member_id", member).await?;
            member
        }
        None => {
            defaults.push(AppliedDefault {
                path: root_path_seed.clone(),
                field: "responsible_member_id".into(),
                value: json!(caller),
                reason: "the member who instantiates the template becomes every team's \
                         responsible member, whose budget the teams' runs count against"
                    .into(),
            });
            caller
        }
    };
    let mut new_projects: Vec<TemplateProject> = Vec::new();
    let mut existing: BTreeMap<ProjectId, Project> = BTreeMap::new();
    let mut taken: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let root_project = match (&root_resolved.version.project, input.project_id) {
        (Some(_), Some(_)) => {
            return Err(Error::invalid_input(
                "this template version declares a project of its own; leave project_id out",
            ));
        }
        (None, None) => {
            return Err(Error::invalid_input(
                "project_id is required: name the project the teams work in",
            ));
        }
        (Some(project), None) => ProjectSlot::New(project.clone()),
        (None, Some(id)) => {
            let project = load_project(cx, id).await?;
            if project.archived_at.is_some() {
                return Err(Error::conflict("the project is archived"));
            }
            ProjectSlot::Existing(project)
        }
    };
    let mut teams: Vec<PreviewTeam> = Vec::new();
    let mut nodes: Vec<(TemplateNode, Option<usize>)> = Vec::new();
    let mut queue: Vec<Pending> = vec![Pending {
        reference: root.clone(),
        parent: None,
        child_key: None,
        project: root_project,
        ordinal: 1,
    }];
    let mut cursor = 0;
    while cursor < queue.len() {
        let pending = queue[cursor].clone();
        cursor += 1;
        if teams.len() >= MAX_TEAMS {
            return Err(Error::invalid_input(format!(
                "this instantiation would create more than {MAX_TEAMS} teams"
            )));
        }
        let resolved = by_ref[&pending.reference].clone();
        let node = resolved.version.node.clone();
        let (project, project_index, announce) = match &pending.project {
            ProjectSlot::Existing(project) => {
                existing.insert(project.id, project.clone());
                (
                    PreviewProject {
                        id: Some(project.id),
                        key: project.key.clone(),
                        name: project.name.clone(),
                        new: false,
                    },
                    None,
                    false,
                )
            }
            ProjectSlot::New(declared) => {
                let key = project_key(&declared.key)?.to_owned();
                let (index, announce) = match new_projects.iter().position(|p| p.key == key) {
                    Some(index) => (index, false),
                    None => {
                        if cx
                            .tenant()
                            .project_key_taken(&key)
                            .await
                            .map_err(internal)?
                        {
                            return Err(Error::conflict(format!(
                                "the template creates a project with the key {key}, which is or was used in the organization"
                            )));
                        }
                        new_projects.push(declared.clone());
                        (new_projects.len() - 1, true)
                    }
                };
                (
                    PreviewProject {
                        id: None,
                        key,
                        name: declared.name.trim().to_owned(),
                        new: true,
                    },
                    Some(index),
                    announce,
                )
            }
        };
        let project_slot = project.key.clone();
        if !taken.contains_key(&project_slot) {
            let slugs = match project.id {
                Some(id) => cx
                    .tenant()
                    .team_slugs(id.uuid())
                    .await
                    .map_err(internal)?
                    .into_iter()
                    .collect(),
                None => BTreeSet::new(),
            };
            taken.insert(project_slot.clone(), slugs);
        }
        let is_root = pending.parent.is_none();
        let base_name = if is_root {
            input.name.clone().unwrap_or_else(|| node.name.clone())
        } else {
            node.name.clone()
        };
        let base_name = required("name", &base_name, NAME_MAX_CHARS)?.to_owned();
        let base_slug = if is_root {
            input
                .slug
                .clone()
                .or_else(|| node.slug.clone())
                .unwrap_or_else(|| slugify(&base_name))
        } else {
            node.slug.clone().unwrap_or_else(|| slugify(&base_name))
        };
        let base_slug = check_slug("slug", &base_slug)?.to_owned();
        let used = taken.get_mut(&project_slot).expect("inserted above");
        let (slug, name) = if is_root {
            if used.contains(&base_slug) {
                return Err(Error::conflict(format!(
                    "a team of the project {} already has the slug {base_slug}; pass slug",
                    project.key
                )));
            }
            (base_slug, base_name)
        } else {
            let mut number = pending.ordinal;
            loop {
                let candidate = if number == 1 {
                    base_slug.clone()
                } else {
                    format!("{base_slug}-{number}")
                };
                if !used.contains(&candidate) {
                    let name = if number == 1 {
                        base_name.clone()
                    } else {
                        format!("{base_name} {number}")
                    };
                    break (candidate, name);
                }
                number += 1;
            }
        };
        used.insert(slug.clone());
        let path = match &pending.parent {
            Some(parent) => format!("{parent}/{slug}"),
            None => slug.clone(),
        };
        let (target_worker_id, target_pool) = match (input.target_worker_id, &target_pool) {
            (Some(worker), _) => (Some(worker), None),
            (None, Some(pool)) => (None, Some(pool.clone())),
            (None, None) => (None, node.target_pool.clone()),
        };
        if target_worker_id.is_none() && target_pool.is_none() {
            let default_pool = match project.id.and_then(|id| existing.get(&id)) {
                Some(project) => json!(project.default_pool),
                None => Value::Null,
            };
            defaults.push(AppliedDefault {
                path: path.clone(),
                field: "target_pool".into(),
                value: default_pool,
                reason: "the project's default pool decides where the team runs".into(),
            });
        }
        defaults.push(AppliedDefault {
            path: path.clone(),
            field: "visibility".into(),
            value: json!("organization"),
            reason: "every member of the organization sees the team".into(),
        });
        if announce {
            defaults.push(AppliedDefault {
                path: path.clone(),
                field: "project.visibility".into(),
                value: json!("organization"),
                reason: "every member of the organization sees the new project".into(),
            });
        }
        node_defaults(&path, &node, &mut defaults);
        for child in &resolved.version.children {
            let child_ref = TemplateRef {
                template: child.template.clone(),
                version: child.version,
            };
            let child_project = match child.project {
                ChildProject::Inherit => pending.project.clone(),
                ChildProject::Own => ProjectSlot::New(
                    by_ref[&child_ref].version.project.clone().ok_or_else(|| {
                        Error::invalid_input(format!(
                            "child {}: project own needs a child version that declares a project",
                            child.key
                        ))
                    })?,
                ),
            };
            for ordinal in 1..=child.min_standing {
                queue.push(Pending {
                    reference: child_ref.clone(),
                    parent: Some(path.clone()),
                    child_key: Some(child.key.clone()),
                    project: child_project.clone(),
                    ordinal,
                });
            }
        }
        teams.push(PreviewTeam {
            parent_path: pending.parent.clone(),
            template: resolved.slug.clone(),
            version: resolved.version.version,
            child_key: pending.child_key.clone(),
            key: format!("{}/{slug}", project.key),
            name,
            slug,
            project,
            harness: node.harness,
            repo_access: node.repo_access.unwrap_or(RepoAccess::None),
            target_worker_id,
            target_pool,
            responsible_member_id: responsible,
            reports_to_member_id: if is_root { reports_to } else { None },
            parent_team_id: if is_root { input.parent_team_id } else { None },
            grants: effective_grants(&node),
            agents: preview_agents(&node),
            rules: node.rules.iter().map(|r| r.key.clone()).collect(),
            children: resolved.version.children.clone(),
            path,
        });
        nodes.push((node, project_index));
    }
    let preview = sealed(InstantiatePreview {
        hash: String::new(),
        template: slug,
        version: root.version,
        teams,
        projects: new_projects,
        defaults,
    })?;
    Ok(Plan {
        preview,
        teams: nodes,
        closure,
    })
}

#[derive(Debug, Clone)]
enum ProjectSlot {
    Existing(Project),
    New(TemplateProject),
}

#[derive(Debug, Clone)]
struct Pending {
    reference: TemplateRef,
    parent: Option<String>,
    child_key: Option<String>,
    project: ProjectSlot,
    ordinal: u32,
}

/// Which templates to list.
#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TemplateListInput {
    /// Include archived templates. Defaults to false.
    pub include_archived: Option<bool>,
}

/// Every template the organization can instantiate.
#[derive(Debug, Serialize, JsonSchema)]
pub struct TemplatePage {
    /// The organization's templates by slug, then the built-in ones.
    pub items: Vec<Template>,
}

pub struct TemplateList;

impl Operation for TemplateList {
    type Input = TemplateListInput;
    type Output = TemplatePage;

    const DEF: OperationDef = OperationDef {
        name: "template.list",
        summary: "List team templates",
        description: "Lists the organization's team templates by slug and then the built-in ones, \
            each with its versions and the active teams instantiated from each version. Archived \
            templates are left out unless asked for.",
        http: HttpBinding::get("/v1/templates"),
        capability: Capability::Issues,
        effect: Effect::Read,
        exposure: Exposure::ALL,
        example: r#"{"include_archived": false}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        Ok(TemplatePage {
            items: load_templates(cx, input.include_archived.unwrap_or(false)).await?,
        })
    }
}

/// The template and version to read.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TemplateGetInput {
    /// The template's slug.
    pub template: String,
    /// The version. Defaults to the current one.
    pub version: Option<u32>,
}

pub struct TemplateGet;

impl Operation for TemplateGet {
    type Input = TemplateGetInput;
    type Output = TemplateDetail;

    const DEF: OperationDef = OperationDef {
        name: "template.get",
        summary: "Get a team template",
        description: "Returns a team template with one version's content: the team it describes \
            and its child entries, each with the newest version of the child template.",
        http: HttpBinding::get("/v1/templates/{template}"),
        capability: Capability::Issues,
        effect: Effect::Read,
        exposure: Exposure::ALL,
        example: r#"{"template": "gremlet", "version": 1}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        detail(cx, input.template.trim(), input.version).await
    }
}

/// A new template and its first version.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TemplateCreateInput {
    /// The template's handle, unique in the organization: lowercase letters, digits, and
    /// hyphens. The built-in slugs are taken.
    pub slug: String,
    /// The display name, 1 to 200 characters.
    pub name: String,
    /// What the template is for, at most 2000 characters.
    pub description: Option<String>,
    /// Version 1.
    pub version: TemplateVersionInput,
}

pub struct TemplateCreate;

impl Operation for TemplateCreate {
    type Input = TemplateCreateInput;
    type Output = TemplateDetail;

    const DEF: OperationDef = OperationDef {
        name: "template.create",
        summary: "Create a team template",
        description: "Creates a team template with its first version and returns it. A version is \
            one team and its child entries, which name other templates at pinned versions; a \
            template that would contain itself is refused. Owners and admins only.",
        http: HttpBinding::post("/v1/templates").created(),
        capability: Capability::Teams,
        effect: Effect::Write,
        exposure: PEOPLE,
        example: r#"{"slug": "product", "name": "Product", "description": "A product team over a development team.", "version": {"node": {"name": "Product", "harness": "claude_code", "disciplines": ["product"], "repo_access": "read", "grants": [{"capability": "staffing"}], "lead": {"name": "Wren", "model": "haiku", "effort": "low"}}, "children": [{"key": "development", "template": "development-codex", "version": 1, "min_standing": 1, "max_total": 2}]}}"#,
    };

    async fn authorize(cx: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(managers_only(cx, Self::DEF.capability, "create templates"))
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let description = input.description.unwrap_or_default();
        publish(
            cx,
            &input.slug,
            Some((&input.name, &description, TemplateSource::Authored)),
            input.version,
        )
        .await
    }
}

/// The template and its next version.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TemplatePublishInput {
    /// The template's slug.
    pub template: String,
    /// The next version: the team, the project, and the child entries as a whole.
    pub version: TemplateVersionInput,
}

pub struct TemplatePublish;

impl Operation for TemplatePublish {
    type Input = TemplatePublishInput;
    type Output = TemplateDetail;

    const DEF: OperationDef = OperationDef {
        name: "template.publish",
        summary: "Publish a version of a team template",
        description: "Publishes the next version of a template, child entries included, makes it \
            the current one, and returns it. Published versions never change, and teams already \
            instantiated keep the version they came from. A built-in template is refused. Owners \
            and admins only.",
        http: HttpBinding::post("/v1/templates/{template}/publish"),
        capability: Capability::Teams,
        effect: Effect::Write,
        exposure: PEOPLE,
        example: r#"{"template": "research", "version": {"note": "A development team stands under research.", "node": {"name": "Research", "harness": "claude_code", "disciplines": ["research"], "repo_access": "read", "grants": [{"capability": "staffing"}], "lead": {"name": "Wren", "model": "haiku", "effort": "low"}}, "children": [{"key": "development", "template": "development-codex", "version": 1, "min_standing": 1, "max_total": 2}]}}"#,
    };

    async fn authorize(cx: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(managers_only(cx, Self::DEF.capability, "publish templates"))
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        publish(cx, &input.template, None, input.version).await
    }
}

/// The team to save and the template to save it as.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TemplateSaveTeamInput {
    /// The team.
    pub team_id: TeamId,
    /// The template's slug. A template of the organization with this slug gets a new version;
    /// otherwise a new template is created.
    pub template: String,
    /// The new template's name. Defaults to the team's. Ignored for a new version.
    pub name: Option<String>,
    /// The new template's description. Ignored for a new version.
    pub description: Option<String>,
    /// What changed in this version.
    pub note: Option<String>,
}

pub struct TemplateSaveTeam;

impl Operation for TemplateSaveTeam {
    type Input = TemplateSaveTeamInput;
    type Output = TemplateDetail;

    const DEF: OperationDef = OperationDef {
        name: "template.save_team",
        summary: "Save a team as a template",
        description: "Saves a team as a new template, or as the next version of one of the \
            organization's templates: its name, purpose, harness, disciplines, instructions, \
            repository access, pool, grants, lead and roster, and the rules it owns. The child \
            entries are those of the version the team was instantiated from, if any. Avatars, \
            the worker, the members, and memory are not saved. Owners and admins only.",
        http: HttpBinding::post("/v1/teams/{team_id}/save-as-template"),
        capability: Capability::Teams,
        effect: Effect::Write,
        exposure: PEOPLE,
        example: r#"{"team_id": "team_019ad6a0c3e47b2a9f1d5e8c4b7a6d30", "template": "platform-team", "name": "Platform team", "note": "Saved from the platform team."}"#,
    };

    async fn authorize(cx: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(managers_only(
            cx,
            Self::DEF.capability,
            "save teams as templates",
        ))
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let team = load_team(cx, input.team_id).await?;
        let agent_spec = |agent: &super::agent::Agent| AgentSpec {
            name: agent.name.clone(),
            handle: Some(agent.handle.clone()),
            role_description: Some(agent.role_description.clone()).filter(|s| !s.is_empty()),
            instructions: Some(agent.instructions.clone()).filter(|s| !s.is_empty()),
            model: agent.model.clone(),
            effort: agent.effort.clone(),
            tools: agent.tools.clone(),
            repo_access: agent.repo_access,
            repositories: (!agent.repositories.is_empty()).then(|| {
                agent
                    .repositories
                    .iter()
                    .map(|(repository_id, repo_access)| RepositoryAccess {
                        repository_id: *repository_id,
                        repo_access: *repo_access,
                    })
                    .collect()
            }),
            avatar_seed: None,
        };
        let lead = team
            .agents
            .iter()
            .find(|a| a.kind == AgentKind::Lead)
            .ok_or_else(|| Error::conflict("the team has no lead"))?;
        let mut rules = Vec::new();
        for row in team_rules(cx, team.id).await? {
            let selector: Selector = serde_json::from_value(row.selector).map_err(internal)?;
            if selector.teams.is_some() {
                return Err(Error::conflict(format!(
                    "the team's rule {} names teams, which a template cannot carry; change the rule first",
                    row.key
                )));
            }
            rules.push(TemplateRule {
                key: row.key,
                description: row.description,
                selector: TemplateSelector {
                    disciplines: selector.disciplines,
                    roles: selector.roles,
                    labels: selector.labels,
                    paths: selector.paths,
                },
                load_mode: row.load_mode.parse().map_err(internal)?,
                enabled: row.enabled,
                body: row.body,
            });
        }
        let children = match &team.template {
            Some(link) => {
                resolve(cx, None, &link.template, link.version)
                    .await?
                    .version
                    .children
            }
            None => Vec::new(),
        };
        let version = TemplateVersionInput {
            node: TemplateNode {
                name: team.name.clone(),
                slug: Some(team.slug.clone()),
                purpose: Some(team.purpose.clone()).filter(|s| !s.is_empty()),
                harness: team.harness,
                harness_version_pin: team.harness_version_pin.clone(),
                disciplines: team.disciplines.clone(),
                instructions: Some(team.instructions.clone()).filter(|s| !s.is_empty()),
                repo_access: Some(team.repo_access),
                target_pool: team.target_pool.clone(),
                grants: Some(team.grants.clone()),
                lead: agent_spec(lead),
                roster: team
                    .agents
                    .iter()
                    .filter(|a| a.kind == AgentKind::Subagent)
                    .map(agent_spec)
                    .collect(),
                rules,
            },
            project: None,
            children,
            note: input.note.unwrap_or_default(),
        };
        let slug = check_slug("template", &input.template)?.to_owned();
        let exists = cx
            .tenant()
            .get_template(&slug, false)
            .await
            .map_err(internal)?
            .is_some();
        if exists {
            return publish(cx, &slug, None, version).await;
        }
        let name = input.name.unwrap_or_else(|| team.name.clone());
        let description = input.description.unwrap_or_else(|| team.purpose.clone());
        publish(
            cx,
            &slug,
            Some((&name, &description, TemplateSource::Authored)),
            version,
        )
        .await
    }
}

/// The template to archive or restore.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TemplateArchiveInput {
    /// The template's slug.
    pub template: String,
}

async fn set_archived(cx: &mut Cx, slug: &str, archived: bool) -> Result<TemplateDetail> {
    let row = lock_template(cx, slug.trim()).await?;
    cx.tenant()
        .archive_template(row.id, archived)
        .await
        .map_err(internal)?;
    let detail = detail(cx, &row.slug, None).await?;
    changed(cx, row.id, ChangeKind::Updated, &detail)?;
    Ok(detail)
}

pub struct TemplateArchive;

impl Operation for TemplateArchive {
    type Input = TemplateArchiveInput;
    type Output = TemplateDetail;

    const DEF: OperationDef = OperationDef {
        name: "template.archive",
        summary: "Archive a team template",
        description: "Archives a template: it leaves the list and is not instantiated, while the \
            teams made from it and the templates that point at its versions keep working. \
            template.restore brings it back. A built-in template is refused. Owners and admins \
            only.",
        http: HttpBinding::post("/v1/templates/{template}/archive"),
        capability: Capability::Teams,
        effect: Effect::Write,
        exposure: PEOPLE,
        example: r#"{"template": "research"}"#,
    };

    async fn authorize(cx: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(managers_only(cx, Self::DEF.capability, "archive templates"))
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        set_archived(cx, &input.template, true).await
    }
}

pub struct TemplateRestore;

impl Operation for TemplateRestore {
    type Input = TemplateArchiveInput;
    type Output = TemplateDetail;

    const DEF: OperationDef = OperationDef {
        name: "template.restore",
        summary: "Restore an archived team template",
        description: "Brings an archived template back into the list, where it can be \
            instantiated again. Restoring a template that is not archived changes nothing. Owners \
            and admins only.",
        http: HttpBinding::post("/v1/templates/{template}/restore"),
        capability: Capability::Teams,
        effect: Effect::Write,
        exposure: PEOPLE,
        example: r#"{"template": "research"}"#,
    };

    async fn authorize(cx: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(managers_only(cx, Self::DEF.capability, "restore templates"))
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        set_archived(cx, &input.template, false).await
    }
}

pub struct TemplateInstantiatePreview;

impl Operation for TemplateInstantiatePreview {
    type Input = TemplateInstantiatePreviewInput;
    type Output = InstantiatePreview;

    const DEF: OperationDef = OperationDef {
        name: "template.instantiate_preview",
        summary: "Preview instantiating a team template",
        description: "Shows what instantiating a template version would create, without creating \
            anything: every standing team of its subtree with its reporting line, project, \
            harness, agents and models, worker or pool, grants, and repository access, any \
            project a version declares, and every default Gremlet would apply for a field the \
            templates leave out. Pass its hash to template.instantiate.",
        http: HttpBinding::post("/v1/templates/{template}/instantiate-preview"),
        capability: Capability::Issues,
        effect: Effect::Read,
        exposure: Exposure::ALL,
        example: r#"{"template": "gremlet", "project_id": "prj_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        Ok(plan(cx, &input).await?.preview)
    }
}

/// What an instantiation created.
#[derive(Debug, Serialize, JsonSchema)]
pub struct TemplateInstantiation {
    /// The teams, in the order of the preview.
    pub teams: Vec<Team>,
    /// The projects it created.
    pub projects: Vec<Project>,
    /// The preview it applied.
    pub preview: InstantiatePreview,
}

pub struct TemplateInstantiate;

impl Operation for TemplateInstantiate {
    type Input = TemplateInstantiateInput;
    type Output = TemplateInstantiation;

    const DEF: OperationDef = OperationDef {
        name: "template.instantiate",
        summary: "Instantiate a team template",
        description: "Creates the teams of a template version's subtree exactly as its preview \
            showed them: the root team where it is placed, and under it the standing minimum of \
            each child entry, with their reporting lines, any projects the versions declare, and \
            the rules the templates carry. Each team records its version and the defaults it got. \
            Refused with a conflict when anything changed since the preview with this hash. \
            Owners and admins only.",
        http: HttpBinding::post("/v1/templates/{template}/instantiate"),
        capability: Capability::Teams,
        effect: Effect::Write,
        exposure: PEOPLE,
        example: r#"{"template": "development-codex", "project_id": "prj_019ad6a0c3e47b2a9f1d5e8c4b7a6d30", "slug": "codex-development", "reports_to_member_id": "mem_019ad6a0c3e47b2a9f1d5e8c4b7a6d30", "responsible_member_id": "mem_019ad6a0c3e47b2a9f1d5e8c4b7a6d30", "preview_hash": "a121932bc4f5a367da6a1e91eb97bee67d8dfdd769d69d919ee07b2fde4a32fd"}"#,
    };

    async fn authorize(cx: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(managers_only(
            cx,
            Self::DEF.capability,
            "instantiate templates",
        ))
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let plan = plan(cx, &input.placement()).await?;
        if plan.preview.hash != input.preview_hash.trim() {
            return Err(Error::conflict(
                "the preview changed since it was shown; preview the instantiation again",
            ));
        }
        apply(cx, plan, TeamOrigin::Standing, None).await
    }
}

/// Creates the teams of a plan, each with `origin`. The root team fills `root_child_id` of its parent's
/// template when a hire makes it.
pub(crate) async fn apply(
    cx: &mut Cx,
    plan: Plan,
    origin: TeamOrigin,
    root_child_id: Option<Uuid>,
) -> Result<TemplateInstantiation> {
    if plan
        .closure
        .iter()
        .any(|resolved| resolved.source == TemplateSource::Builtin)
    {
        store_builtins(cx).await?;
    }
    let mut projects = Vec::new();
    for declared in &plan.preview.projects {
        projects.push(
            ProjectCreate::execute(
                cx,
                ProjectCreateInput {
                    name: declared.name.clone(),
                    key: Some(declared.key.clone()),
                    instructions: declared.instructions.clone(),
                    default_pool: None,
                    visibility: None,
                    settings: None,
                    repository: None,
                },
            )
            .await?,
        );
    }
    let mut created: BTreeMap<String, Team> = BTreeMap::new();
    let mut teams = Vec::new();
    for (preview, (node, project_index)) in plan.preview.teams.iter().zip(&plan.teams) {
        let (_, version_id, _) = stored(cx, &preview.template, preview.version)
            .await?
            .ok_or_else(|| Error::internal("an instantiated template version is missing"))?;
        let child_id = match (&preview.parent_path, &preview.child_key) {
            (Some(parent), Some(key)) => {
                let parent_team = &created[parent];
                let parent_link = parent_team
                    .template
                    .as_ref()
                    .ok_or_else(|| Error::internal("a parent team lost its template"))?;
                let (_, parent_version_id, _) =
                    stored(cx, &parent_link.template, parent_link.version)
                        .await?
                        .ok_or_else(|| Error::internal("a parent's version is missing"))?;
                cx.tenant()
                    .template_children(parent_version_id)
                    .await
                    .map_err(internal)?
                    .into_iter()
                    .find(|child| &child.key == key)
                    .map(|child| child.id)
            }
            (None, _) => root_child_id,
            _ => None,
        };
        let project_id = match project_index {
            Some(index) => projects[*index].id,
            None => preview
                .project
                .id
                .ok_or_else(|| Error::internal("a preview's project has no id"))?,
        };
        let parent_team_id = match &preview.parent_path {
            Some(parent) => Some(created[parent].id),
            None => preview.parent_team_id,
        };
        let defaults: Vec<&AppliedDefault> = plan
            .preview
            .defaults
            .iter()
            .filter(|d| d.path == preview.path)
            .collect();
        let team = create_team(
            cx,
            TeamCreateInput {
                project_id,
                name: preview.name.clone(),
                slug: Some(preview.slug.clone()),
                purpose: node.purpose.clone(),
                harness: node.harness,
                harness_version_pin: node.harness_version_pin.clone(),
                disciplines: Some(node.disciplines.clone()),
                instructions: node.instructions.clone(),
                repo_access: Some(preview.repo_access),
                repositories: None,
                origin: Some(origin),
                parent_team_id,
                reports_to_member_id: preview.reports_to_member_id,
                target_worker_id: preview.target_worker_id,
                target_pool: preview.target_pool.clone(),
                responsible_member_id: Some(preview.responsible_member_id),
                visibility: None,
                settings: Some(json!({ "defaults_applied": defaults })),
                grants: Some(preview.grants.clone()),
                lead: node.lead.clone(),
            },
            &node.roster,
            Some(TemplateLink {
                version_id,
                child_id,
            }),
        )
        .await?;
        let author = member_of(cx).uuid();
        for rule in &node.rules {
            let selector = serde_json::to_value(rule.selector.selector()).map_err(internal)?;
            create_team_rule(
                cx,
                team.id,
                &rule.key,
                &NewRuleVersion {
                    description: rule.description.trim(),
                    selector: &selector,
                    load_mode: rule.load_mode.as_str(),
                    enabled: rule.enabled,
                    body: &rule.body,
                    restored_from_version: None,
                    author_member_id: author,
                    author_run_id: None,
                },
            )
            .await?;
        }
        created.insert(preview.path.clone(), team.clone());
        teams.push(team);
    }
    Ok(TemplateInstantiation {
        teams,
        projects,
        preview: plan.preview,
    })
}

/// The template version to export.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TemplateExportInput {
    /// The template's slug.
    pub template: String,
    /// The version. Defaults to the current one.
    pub version: Option<u32>,
}

/// A template file and the name to save it under.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ExportedTemplate {
    /// A file name ending in .gremlet-template.json.
    pub file_name: String,
    /// The file's content.
    pub file: TemplateFile,
}

/// The template file of a version and its closure: the root first, then each template the
/// tree reaches, every one with exactly the versions reached.
async fn export(cx: &mut Cx, root: &TemplateRef) -> Result<TemplateFile> {
    let mut resolved = closure(cx, None, root).await?;
    resolved.reverse();
    let mut templates: Vec<FileTemplate> = Vec::new();
    for item in resolved {
        match templates.iter_mut().find(|t| t.slug == item.slug) {
            Some(template) => template.versions.push(item.version),
            None => templates.push(FileTemplate {
                slug: item.slug,
                name: item.name,
                description: item.description,
                versions: vec![item.version],
            }),
        }
    }
    for template in &mut templates {
        template.versions.sort_by_key(|v| v.version);
    }
    Ok(TemplateFile {
        format: FORMAT,
        root: root.clone(),
        templates,
    })
}

pub struct TemplateExport;

impl Operation for TemplateExport {
    type Input = TemplateExportInput;
    type Output = ExportedTemplate;

    const DEF: OperationDef = OperationDef {
        name: "template.export",
        summary: "Export a team template",
        description: "Returns a template file: one JSON document with the version, every template \
            version its tree reaches, and the rules they carry. Secrets, accounts, members, \
            workers, and memory are never in it.",
        http: HttpBinding::get("/v1/templates/{template}/export"),
        capability: Capability::Issues,
        effect: Effect::Read,
        exposure: Exposure::ALL,
        example: r#"{"template": "gremlet"}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let slug = input.template.trim().to_owned();
        let template = load_template(cx, &slug).await?;
        let version = input.version.unwrap_or(template.current_version);
        let file = export(
            cx,
            &TemplateRef {
                template: slug.clone(),
                version,
            },
        )
        .await?;
        Ok(ExportedTemplate {
            file_name: format!("{slug}-v{version}.gremlet-template.json"),
            file,
        })
    }
}

/// add: the version is new here; skip: it is already here with the same content.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ImportAction {
    /// Stored by the import.
    Add,
    /// Already stored with the same content.
    Skip,
}

/// A version of the file and what the import does with it.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct ImportVersion {
    /// The template's slug.
    pub template: String,
    /// The version.
    pub version: u32,
    /// add or skip.
    pub action: ImportAction,
}

/// A version the import cannot store.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct ImportConflict {
    /// The template's slug.
    pub template: String,
    /// The version.
    pub version: u32,
    /// Why it cannot be stored.
    pub reason: String,
}

/// A node of the file's tree: each child entry once, with its count range.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct PreviewNode {
    /// The chain of entry keys from the root template's slug, joined by slashes.
    pub path: String,
    /// The path of the node above. Null for the root.
    pub parent_path: Option<String>,
    /// The template's slug.
    pub template: String,
    /// The version.
    pub version: u32,
    /// The child entry. Null for the root.
    pub child_key: Option<String>,
    /// The entry's standing minimum. Null for the root.
    pub min_standing: Option<u32>,
    /// The entry's maximum. Null for the root.
    pub max_total: Option<u32>,
    /// A new project the node works in. Null: its parent's, or for the root the project it
    /// is instantiated into.
    pub project: Option<TemplateProject>,
    /// The team's name.
    pub name: String,
    /// The harness.
    pub harness: Harness,
    /// The repository access the file states. Null: not stated.
    pub repo_access: Option<RepoAccess>,
    /// The pool the file states. Null: not stated.
    pub target_pool: Option<String>,
    /// The grants the file states.
    pub grants: Vec<TeamGrant>,
    /// The lead first, then the roster.
    pub agents: Vec<PreviewAgent>,
    /// The keys of the rules it carries.
    pub rules: Vec<String>,
}

/// What an import would store, what it refuses, and the defaults its teams would get.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct ImportPreview {
    /// A hash of everything below: template.import_apply refuses when it differs.
    pub hash: String,
    /// The file's root version.
    pub root: TemplateRef,
    /// Every version of the file, children before their parents.
    pub versions: Vec<ImportVersion>,
    /// Versions that cannot be stored. When there is one, template.import_apply refuses.
    pub conflicts: Vec<ImportConflict>,
    /// The tree from the root.
    pub tree: Vec<PreviewNode>,
    /// Every value Gremlet would fill in for a field the file leaves out.
    pub defaults: Vec<AppliedDefault>,
}

/// The file to read.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TemplateImportPreviewInput {
    /// The template file.
    pub file: TemplateFile,
}

/// The file and the preview that was shown.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TemplateImportApplyInput {
    /// The template file.
    pub file: TemplateFile,
    /// The hash of the preview that was shown.
    pub preview_hash: String,
}

/// Checks a file and previews its import, with the closure it resolved.
async fn import_preview(
    cx: &mut Cx,
    file: &TemplateFile,
) -> Result<(ImportPreview, Vec<Resolved>)> {
    if file.format != FORMAT {
        return Err(Error::invalid_input(format!(
            "the file has format {}; this version of Gremlet reads format {FORMAT}",
            file.format
        )));
    }
    let mut slugs = BTreeSet::new();
    let mut count = 0;
    for template in &file.templates {
        let slug = check_slug("template slug", &template.slug)?;
        if !slugs.insert(slug.to_owned()) {
            return Err(Error::invalid_input(format!(
                "the file has the template {slug} twice"
            )));
        }
        required("template name", &template.name, NAME_MAX_CHARS)?;
        optional(
            "template description",
            Some(&template.description),
            DESCRIPTION_MAX_CHARS,
        )?;
        let mut numbers = BTreeSet::new();
        for version in &template.versions {
            if version.version == 0 || !numbers.insert(version.version) {
                return Err(Error::invalid_input(format!(
                    "{slug}: versions are numbered from 1, each once"
                )));
            }
            check_version(version).map_err(|error| {
                Error::invalid_input(format!(
                    "{slug} version {}: {}",
                    version.version, error.message
                ))
            })?;
            count += 1;
        }
    }
    if count > MAX_FILE_VERSIONS {
        return Err(Error::invalid_input(format!(
            "the file has more than {MAX_FILE_VERSIONS} versions"
        )));
    }
    let resolved = closure(cx, Some(file), &file.root).await?;
    if resolved.len() != count {
        return Err(Error::invalid_input(
            "the file has versions its root does not reach; a file holds exactly the root's closure",
        ));
    }
    let mut versions = Vec::new();
    let mut conflicts = Vec::new();
    for item in &resolved {
        let content = item.version.content()?;
        let existing = match builtin(&item.slug) {
            Some(template) => match template
                .versions
                .iter()
                .find(|v| v.version == item.version.version)
            {
                Some(version) => Some(version.content()?),
                None => {
                    conflicts.push(ImportConflict {
                        template: item.slug.clone(),
                        version: item.version.version,
                        reason: "a built-in template takes no imported versions".into(),
                    });
                    continue;
                }
            },
            None => match stored(cx, &item.slug, item.version.version).await? {
                Some((_, _, version)) => Some(version.content()?),
                None => None,
            },
        };
        match existing {
            Some(existing) if existing == content => versions.push(ImportVersion {
                template: item.slug.clone(),
                version: item.version.version,
                action: ImportAction::Skip,
            }),
            Some(_) => conflicts.push(ImportConflict {
                template: item.slug.clone(),
                version: item.version.version,
                reason: "this organization already has this version with different content".into(),
            }),
            None => versions.push(ImportVersion {
                template: item.slug.clone(),
                version: item.version.version,
                action: ImportAction::Add,
            }),
        }
    }
    let by_ref: BTreeMap<TemplateRef, &Resolved> =
        resolved.iter().map(|r| (r.reference(), r)).collect();
    let mut tree = Vec::new();
    let mut defaults = Vec::new();
    let mut queue: Vec<(TemplateRef, Option<String>, Option<&TemplateChild>)> =
        vec![(file.root.clone(), None, None)];
    let mut cursor = 0;
    while cursor < queue.len() {
        let (reference, parent, entry) = queue[cursor].clone();
        cursor += 1;
        let item = by_ref[&reference];
        let path = match (&parent, entry) {
            (Some(parent), Some(entry)) => format!("{parent}/{}", entry.key),
            _ => item.slug.clone(),
        };
        let node = &item.version.node;
        let project = match entry {
            Some(entry) if entry.project == ChildProject::Inherit => None,
            _ => item.version.project.clone(),
        };
        node_defaults(&path, node, &mut defaults);
        if node.target_pool.is_none() {
            defaults.push(AppliedDefault {
                path: path.clone(),
                field: "target_pool".into(),
                value: Value::Null,
                reason:
                    "the project's default pool, unless the instantiation names a worker or a pool"
                        .into(),
            });
        }
        tree.push(PreviewNode {
            parent_path: parent.clone(),
            template: item.slug.clone(),
            version: item.version.version,
            child_key: entry.map(|e| e.key.clone()),
            min_standing: entry.map(|e| e.min_standing),
            max_total: entry.map(|e| e.max_total),
            project,
            name: node.name.trim().to_owned(),
            harness: node.harness,
            repo_access: node.repo_access,
            target_pool: node.target_pool.clone(),
            grants: effective_grants(node),
            agents: preview_agents(node),
            rules: node.rules.iter().map(|r| r.key.clone()).collect(),
            path: path.clone(),
        });
        for child in &item.version.children {
            queue.push((
                TemplateRef {
                    template: child.template.clone(),
                    version: child.version,
                },
                Some(path.clone()),
                Some(child),
            ));
        }
    }
    let mut preview = ImportPreview {
        hash: String::new(),
        root: file.root.clone(),
        versions,
        conflicts,
        tree,
        defaults,
    };
    preview.hash = hash_of(&preview)?;
    Ok((preview, resolved))
}

pub struct TemplateImportPreview;

impl Operation for TemplateImportPreview {
    type Input = TemplateImportPreviewInput;
    type Output = ImportPreview;

    const DEF: OperationDef = OperationDef {
        name: "template.import_preview",
        summary: "Preview importing a template file",
        description: "Checks a template file and shows what importing it would do, without storing \
            anything: the resolved tree with each child entry's count range and project, each \
            team's harness, agents and models, repository access, pool, and grants as the file \
            states them, every version it adds or skips, every conflict, and every default Gremlet \
            would apply for a field the file leaves out. A reference cycle and an incomplete \
            closure are refused. Pass its hash to template.import_apply.",
        http: HttpBinding::post("/v1/template-imports/preview"),
        capability: Capability::Issues,
        effect: Effect::Read,
        exposure: Exposure::ALL,
        example: r#"{"file": {"format": 1, "root": {"template": "docs", "version": 1}, "templates": [{"slug": "docs", "name": "Documentation", "description": "Keeps the documentation current.", "versions": [{"version": 1, "node": {"name": "Docs", "harness": "codex", "disciplines": ["documentation"], "repo_access": "write", "grants": [], "lead": {"name": "Quill", "model": "gpt-6-luna", "effort": "low"}}}]}]}}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        Ok(import_preview(cx, &input.file).await?.0)
    }
}

/// What an import stored.
#[derive(Debug, Serialize, JsonSchema)]
pub struct TemplateImport {
    /// Every template the file holds, as it now is.
    pub templates: Vec<Template>,
    /// The preview it applied.
    pub preview: ImportPreview,
}

pub struct TemplateImportApply;

impl Operation for TemplateImportApply {
    type Input = TemplateImportApplyInput;
    type Output = TemplateImport;

    const DEF: OperationDef = OperationDef {
        name: "template.import_apply",
        summary: "Import a template file",
        description: "Stores the versions of a template file exactly as its preview showed them: a \
            new template is imported, and a template the organization has gets the versions it \
            lacks. Refused with a conflict when the file has conflicts or anything changed since \
            the preview with this hash. Owners and admins only.",
        http: HttpBinding::post("/v1/template-imports"),
        capability: Capability::Teams,
        effect: Effect::Write,
        exposure: PEOPLE,
        example: r#"{"file": {"format": 1, "root": {"template": "docs", "version": 1}, "templates": [{"slug": "docs", "name": "Documentation", "versions": [{"version": 1, "node": {"name": "Docs", "harness": "codex", "repo_access": "write", "grants": [], "lead": {"name": "Quill", "model": "gpt-6-luna", "effort": "low"}}}]}]}, "preview_hash": "0a76d05fc6e3e8f7b10daa6ff398f673fde6089da6b4f48d341227852f82fcfe"}"#,
    };

    async fn authorize(cx: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(managers_only(cx, Self::DEF.capability, "import templates"))
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let (preview, resolved) = import_preview(cx, &input.file).await?;
        if !preview.conflicts.is_empty() {
            return Err(Error::conflict(format!(
                "the file conflicts with this organization's templates: {}",
                preview
                    .conflicts
                    .iter()
                    .map(|c| format!("{} version {} ({})", c.template, c.version, c.reason))
                    .collect::<Vec<_>>()
                    .join("; ")
            )));
        }
        if preview.hash != input.preview_hash.trim() {
            return Err(Error::conflict(
                "the preview changed since it was shown; preview the import again",
            ));
        }
        let publisher = member_of(cx);
        let mut touched: Vec<String> = Vec::new();
        for item in &resolved {
            if !touched.contains(&item.slug) {
                touched.push(item.slug.clone());
            }
            let adds = preview.versions.iter().any(|v| {
                v.template == item.slug
                    && v.version == item.version.version
                    && v.action == ImportAction::Add
            });
            if !adds {
                continue;
            }
            let (id, kind) = match cx
                .tenant()
                .get_template(&item.slug, true)
                .await
                .map_err(internal)?
            {
                Some(row) => (row.id, ChangeKind::Updated),
                None => {
                    let id = Uuid::now_v7();
                    cx.tenant()
                        .insert_template(&NewTemplate {
                            id,
                            slug: &item.slug,
                            name: item.name.trim(),
                            description: item.description.trim(),
                            source: TemplateSource::Imported.as_str(),
                            current_version: version_number(item.version.version)?,
                            created_by_member_id: Some(publisher.uuid()),
                        })
                        .await
                        .map_err(internal)?;
                    (id, ChangeKind::Created)
                }
            };
            publish_version(cx, id, &item.version, None).await?;
            let newest = cx
                .tenant()
                .template_versions(&[id])
                .await
                .map_err(internal)?
                .iter()
                .map(|v| v.version)
                .max()
                .unwrap_or(1);
            cx.tenant()
                .set_template_version(id, newest)
                .await
                .map_err(internal)?;
            let detail = detail(cx, &item.slug, None).await?;
            changed(cx, id, kind, &detail)?;
        }
        let all = load_templates(cx, true).await?;
        Ok(TemplateImport {
            templates: all
                .into_iter()
                .filter(|t| touched.contains(&t.slug))
                .collect(),
            preview,
        })
    }
}
