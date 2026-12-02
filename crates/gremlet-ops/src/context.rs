//! Compiling a team's context (architecture sections 20.4 and 20.5): the candidates and facts
//! the pure compiler in [`gremlet_core::context`] reads, and the bundle a run records.
//!
//! [`context_for_attempt`] is the one call the run assignment makes: it compiles the context
//! of the run's team for the run's issue and responsible member, stores the bundle once by its
//! hash, and names it on the attempt. The effective-context operation runs the same
//! [`compile_team`], so the view cannot disagree with what a run receives.

use gremlet_core::context::{
    self, AgentFacts, Bundle, Candidate, Compilation, Facts, LEAD, RuleOrigin,
};
use gremlet_core::id::{RuleId, RunId, TeamId};
use gremlet_core::model::{AgentKind, ContextKind, LoadMode, OwnerType, RuleSource};
use gremlet_core::{Error, Result};
use gremlet_db::{ProjectRepositoryRow, RuleRow, Sight, TeamRow, Tenant};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::platform::internal;
use crate::runs::repository_name;

/// The project setting that says who receives the repository's own instruction files: absent
/// for the default, `"off"`, or `{"to": <selector>}` (section 20.8).
pub const NATIVE_INSTRUCTIONS: &str = "native_instructions";

/// The project setting that switches its repositories' rules off: `"off"`, for a repository the
/// project does not trust; absent or anything else reads them (section 20.12).
pub const REPOSITORY_RULES: &str = "repository_rules";

/// The key of the implicit rule that stands for the native instruction files.
const NATIVE_KEY: &str = "native-instructions";

/// A compiled bundle and its content address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunContext {
    pub hash: [u8; 32],
    pub bundle: Bundle,
    /// Set when the team's project has a repository that is not checked out for this team,
    /// because the team is outside the addressee of the native instruction files: the reason,
    /// as the run's start and the effective-context view state it.
    pub without_checkout: Option<String>,
}

/// A team's compiled context and whether its runs work without a checkout.
pub(crate) struct TeamContext {
    pub compilation: Compilation,
    pub without_checkout: Option<String>,
}

/// The implicit rule for a project's native instruction files, or none when the project
/// addresses them to nobody. Under the default addressee a team without discipline tags counts
/// as inside; an addressee the project set is applied strictly.
fn native_candidate(settings: &Value, team: &TeamRow) -> Option<Candidate> {
    let (selector, description) = match settings.get(NATIVE_INSTRUCTIONS) {
        Some(Value::String(mode)) if mode == "off" => return None,
        Some(Value::Object(set)) => (
            set.get("to").cloned().unwrap_or_else(|| json!({})),
            "The repository's own instruction files, read by the harness; addressed by the project",
        ),
        _ if team.disciplines.is_empty() => (
            json!({}),
            "The repository's own instruction files, read by the harness; the team has no discipline tags, so it counts as engineering",
        ),
        _ => (
            json!({ "disciplines": ["engineering"] }),
            "The repository's own instruction files, read by the harness; addressed to engineering by default",
        ),
    };
    Some(Candidate {
        rule_id: None,
        kind: ContextKind::Rule,
        owner: OwnerType::Project,
        key: NATIVE_KEY.to_owned(),
        source: RuleSource::NativeFile,
        version: 1,
        description: description.to_owned(),
        selector,
        load_mode: LoadMode::Always,
        enabled: true,
        body: String::new(),
        origin: None,
    })
}

fn candidate(row: RuleRow, repositories: &[ProjectRepositoryRow]) -> Result<Candidate> {
    let origin = match (row.project_repository_id, &row.path, &row.source_commit) {
        (Some(repository), Some(path), Some(commit)) => Some(RuleOrigin {
            repository: repositories
                .iter()
                .find(|r| r.id == repository)
                .map_or_else(String::new, |r| repository_name(&r.remote_url)),
            path: path.clone(),
            commit: commit.clone(),
        }),
        _ => None,
    };
    Ok(Candidate {
        rule_id: Some(RuleId::from_uuid(row.id)),
        kind: row.kind.parse().map_err(internal)?,
        owner: row.owner_type.parse().map_err(internal)?,
        key: row.key,
        source: row.source.parse().map_err(internal)?,
        version: row.version,
        description: row.description,
        selector: row.selector,
        load_mode: row.load_mode.parse().map_err(internal)?,
        enabled: row.enabled,
        body: row.body,
        origin,
    })
}

/// Compiles the context of a team's lead and roster: the rules of the organization, the team's
/// project, the team, and `member_id`, with the roster's own instructions, matched against
/// `labels` (none: no issue). The team's project is read with `sight`.
pub(crate) async fn compile_team(
    tenant: &mut Tenant,
    team: &TeamRow,
    sight: &Sight,
    member_id: Uuid,
    labels: Option<Vec<String>>,
) -> Result<TeamContext> {
    let project = tenant
        .get_project(team.project_id, sight)
        .await
        .map_err(internal)?
        .ok_or_else(|| Error::internal("the team's project is missing"))?;
    let roster = tenant
        .list_agents(&[team.id], false)
        .await
        .map_err(internal)?;
    let handle = |kind: &str, handle: &str| {
        if kind == AgentKind::Lead.as_str() {
            LEAD.to_owned()
        } else {
            handle.to_owned()
        }
    };
    let mut agents = vec![AgentFacts {
        handle: LEAD.to_owned(),
        disciplines: team.disciplines.clone(),
    }];
    agents.extend(
        roster
            .iter()
            .filter(|agent| agent.kind != AgentKind::Lead.as_str())
            .map(|agent| AgentFacts {
                handle: agent.handle.clone(),
                disciplines: team.disciplines.clone(),
            }),
    );
    let instructions: Vec<(String, &str)> = roster
        .iter()
        .map(|agent| {
            (
                handle(&agent.kind, &agent.handle),
                agent.instructions.as_str(),
            )
        })
        .collect();
    let instructions: Vec<(&str, &str)> = instructions
        .iter()
        .map(|(handle, text)| (handle.as_str(), *text))
        .collect();
    let mut candidates =
        context::roster_candidates(&project.instructions, &team.instructions, &instructions);
    let repositories = tenant
        .list_project_repositories(&[project.id])
        .await
        .map_err(internal)?;
    let repository_rules = project.settings.get(REPOSITORY_RULES) != Some(&json!("off"));
    for row in tenant
        .context_candidates(project.id, team.id, member_id)
        .await
        .map_err(internal)?
    {
        if repository_rules || row.source != RuleSource::Repository.as_str() {
            candidates.push(candidate(row, &repositories)?);
        }
    }
    let has_repository = !repositories.is_empty() && team.repo_access != "none";
    let native = has_repository
        .then(|| native_candidate(&project.settings, team))
        .flatten();
    candidates.extend(native.clone());
    let facts = Facts {
        team_id: TeamId::from_uuid(team.id),
        labels,
        agents,
    };
    let compilation = context::compile(&candidates, &facts);
    let lead_admitted = compilation
        .bundle
        .agent(LEAD)
        .is_some_and(|lead| lead.native_files);
    let without_checkout = if repositories.is_empty() {
        None
    } else if team.repo_access == "none" {
        Some(
            "This team has no repository access, so its runs work in a plain directory without a \
             checkout of the project's repository and read none of it."
                .to_owned(),
        )
    } else {
        native.filter(|_| !lead_admitted).map(|native| {
            format!(
                "This team is outside the addressee of the repository's own instruction files \
                 ({}), so its runs work in a plain directory without a checkout of the project's \
                 repository. The project's setting for native instruction files decides this.",
                native.selector
            )
        })
    };
    Ok(TeamContext {
        compilation,
        without_checkout,
    })
}

/// Compiles a run's context and stores the bundle by its hash; compiling unchanged inputs
/// again stores nothing new and returns the same hash. It reads with the team's own sight, as
/// the run's toolset calls do, never with the responsible member's.
pub async fn compile_run(tenant: &mut Tenant, run_id: RunId) -> Result<RunContext> {
    let run = tenant
        .get_run(run_id.uuid())
        .await
        .map_err(internal)?
        .ok_or_else(|| Error::not_found("no run has this id"))?;
    let sight = tenant.team_sight(run.team_id).await.map_err(internal)?;
    let team = tenant
        .get_team(run.team_id, &sight)
        .await
        .map_err(internal)?
        .ok_or_else(|| Error::internal("the run's team is missing"))?;
    let issue = tenant
        .get_issue(run.issue_id, run.responsible_member_id, &sight)
        .await
        .map_err(internal)?
        .ok_or_else(|| Error::internal("the run's issue is missing"))?;
    let TeamContext {
        compilation,
        without_checkout,
    } = compile_team(
        tenant,
        &team,
        &sight,
        run.responsible_member_id,
        Some(issue.labels),
    )
    .await?;
    let bundle = compilation.bundle;
    let hash = bundle.hash();
    let content = serde_json::to_value(&bundle).map_err(internal)?;
    let size = i32::try_from(content.to_string().len()).map_err(internal)?;
    tenant
        .put_context_bundle(&hash, team.id, &content, size)
        .await
        .map_err(internal)?;
    Ok(RunContext {
        hash,
        bundle,
        without_checkout,
    })
}

/// The call the run assignment makes for an attempt it has recorded: compiles the run's
/// context, stores the bundle, and names it on the attempt.
pub async fn context_for_attempt(
    tenant: &mut Tenant,
    run_id: RunId,
    attempt: i32,
) -> Result<RunContext> {
    let context = compile_run(tenant, run_id).await?;
    if !tenant
        .set_attempt_context(run_id.uuid(), attempt, &context.hash)
        .await
        .map_err(internal)?
    {
        return Err(Error::not_found("the run has no attempt with this number"));
    }
    Ok(context)
}

/// The bundle an attempt was recorded with, if any.
pub async fn recorded_context(
    tenant: &mut Tenant,
    run_id: RunId,
    attempt: i32,
) -> Result<Option<RunContext>> {
    let Some(hash) = tenant
        .attempt_context(run_id.uuid(), attempt)
        .await
        .map_err(internal)?
    else {
        return Ok(None);
    };
    let content = tenant
        .get_context_bundle(&hash)
        .await
        .map_err(internal)?
        .ok_or_else(|| Error::internal("an attempt names a bundle that is not stored"))?;
    let bundle: Bundle = serde_json::from_value(content).map_err(internal)?;
    let hash = hash
        .try_into()
        .map_err(|_| Error::internal("a stored bundle hash is not 32 bytes"))?;
    Ok(Some(RunContext {
        hash,
        bundle,
        without_checkout: None,
    }))
}
