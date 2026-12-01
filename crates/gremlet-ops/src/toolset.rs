//! The injected toolset on the platform (architecture sections 9.2, 9.3, and 9.5): a tool call
//! from an agent of a run becomes an operation called as that team, acting for the run's
//! responsible member. The registry admits a team's call only while the attempt it came from is
//! the run's live one, for an operation of a capability group the team holds, by an agent whose
//! audience includes it, within the write limits; a writing call carries the worker's call id,
//! so a call sent again returns its first result.

use std::collections::BTreeSet;
use std::sync::Weak;

use async_trait::async_trait;
use gremlet_core::id::{AgentId, MemberId, ProjectId, TeamId};
use gremlet_core::principal::{Principal, TeamCaller};
use gremlet_core::{Error, ErrorCode, Result};
use gremlet_db::{FINISHED_PHASES, Tenant};
use schemars::generate::SchemaSettings;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use crate::operation::{Capability, Effect, OperationDef};
use crate::platform::{Platform, internal};
use crate::registry::Registry;
use crate::runs::{ToolAnswer, ToolCallHandler, ToolCallRequest};
use gremlet_db::Sight;

/// The capability groups every team holds without a grant (section 9.2).
pub const DEFAULT_GROUPS: &[&str] = &["issues", "delegation"];

/// The harness's name for the lead when it does not attribute a call (section 9.3).
const LEAD: &str = "lead";

/// Bounds on what one run and one team may write through the toolset (section 9.5, rule 5),
/// independent of budgets: a runaway loop stops at them with an error the agent can act on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WriteLimits {
    /// Issues one run may create.
    pub issues_per_run: i64,
    /// Comments one run may write.
    pub comments_per_run: i64,
    /// Writing calls of any kind one run may make.
    pub writes_per_run: i64,
    /// Writing calls a team's runs may make in any hour.
    pub writes_per_team_hour: i64,
}

impl Default for WriteLimits {
    fn default() -> Self {
        Self {
            issues_per_run: 50,
            comments_per_run: 200,
            writes_per_run: 500,
            writes_per_team_hour: 1000,
        }
    }
}

/// A tool the platform serves to teams: its definition as a harness lists it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ToolDefinition {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
}

/// One operation of the injected surface, with what decides who gets it.
#[derive(Clone, Debug)]
pub struct CatalogueEntry {
    def: OperationDef,
    input_schema: Value,
}

/// Every operation served on the injected surface, from the registry (section 9.7).
/// Every injected operation the platform can offer a team, with its schemas: the catalogue a
/// run's tool list is drawn from.
pub fn catalogue(registry: &Registry) -> Vec<CatalogueEntry> {
    let mut generator = SchemaSettings::draft2020_12()
        .with(|settings| {
            settings.inline_subschemas = true;
            settings.meta_schema = None;
        })
        .into_generator();
    registry
        .definitions()
        .filter(|def| def.exposure.mcp_injected)
        .map(|def| {
            let (input, _) = registry
                .schemas(def.name, &mut generator)
                .expect("a definition the registry listed has schemas");
            CatalogueEntry {
                def,
                input_schema: serde_json::to_value(input).unwrap_or_else(|_| json!({})),
            }
        })
        .collect()
}

/// The tools a team's lead is given: the injected operations of every group the team holds.
/// Subagents call through the same server, and the platform refuses what their audience
/// leaves out (MCP-11), so this is the whole list a run injects.
pub fn lead_tools(catalogue: &[CatalogueEntry], groups: &BTreeSet<String>) -> Vec<ToolDefinition> {
    catalogue
        .iter()
        .filter(|entry| groups.contains(group(entry.def.capability)))
        .map(|entry| ToolDefinition {
            name: entry.def.tool_name(),
            description: format!("{}. {}", entry.def.summary, entry.def.description),
            input_schema: entry.input_schema.clone(),
        })
        .collect()
}

/// The capability groups a team holds: the defaults, `pull_requests` for a team with access to
/// its project's repositories (a reader gets only its reading operations), and its grants.
pub fn team_groups(
    repo_access: &str,
    grants: impl IntoIterator<Item = String>,
) -> BTreeSet<String> {
    let repositories = matches!(repo_access, "write" | "read").then_some(PULL_REQUESTS);
    DEFAULT_GROUPS
        .iter()
        .chain(repositories.iter())
        .map(|group| (*group).to_owned())
        .chain(grants)
        .collect()
}

/// The group of the pull request operations (MCP-9).
const PULL_REQUESTS: &str = "pull_requests";

/// The team grant that gives an operation's capability (section 9.2). A team is never granted
/// secrets or accounts, so those groups name no grant a team can hold.
fn group(capability: Capability) -> &'static str {
    match capability {
        Capability::Workers => "workers.read",
        other => other.as_str(),
    }
}

/// May this team agent call this operation now? Every check that does not depend on the
/// input: the surface, the attempt, the team's groups, and the agent's audience.
pub(crate) async fn admit(
    tenant: &mut Tenant,
    caller: &TeamCaller,
    def: &OperationDef,
) -> Result<()> {
    let tool = def.tool_name();
    if !def.exposure.mcp_injected {
        return Err(Error::forbidden(format!("{tool} is not a team tool")));
    }
    let run = tenant
        .get_run(caller.run_id.uuid())
        .await
        .map_err(internal)?
        .ok_or_else(|| Error::forbidden("this run does not exist"))?;
    let attempt = tenant.current_attempt(run.id).await.map_err(internal)?;
    let live = run.state != "ended"
        && u32::try_from(run.current_attempt).ok() == Some(caller.attempt)
        && attempt.is_some_and(|attempt| !FINISHED_PHASES.contains(&attempt.phase.as_str()));
    if !live {
        return Err(Error::forbidden(
            "this run has ended or continues elsewhere, so its tools no longer act; end the turn",
        ));
    }
    let grants = tenant
        .team_grants(&[caller.team_id.uuid()])
        .await
        .map_err(internal)?;
    let team = tenant
        .get_team(caller.team_id.uuid(), &Sight::all())
        .await
        .map_err(internal)?
        .ok_or_else(|| Error::forbidden("this team does not exist"))?;
    let groups = team_groups(
        &team.repo_access,
        grants.into_iter().map(|grant| grant.capability),
    );
    let needed = group(def.capability);
    if !groups.contains(needed) {
        return Err(Error::forbidden(format!(
            "{tool} needs the {needed} capability group, which this team is not granted"
        )));
    }
    if !(caller.lead || def.effect == Effect::Read || caller.extra_tools.contains(&tool)) {
        return Err(Error::forbidden(format!(
            "{tool} is the lead's: a subagent reads, and the lead writes for the team; return what \
             you found to the lead"
        )));
    }
    Ok(())
}

/// Refuses a write of `operation` by the run `run` of the team `team` past the limits of the
/// run or the team.
pub(crate) async fn within_limits(
    tenant: &mut Tenant,
    run: Uuid,
    team: Uuid,
    operation: &str,
    limits: &WriteLimits,
) -> Result<()> {
    let per_operation = match operation {
        "issue.create" => Some((limits.issues_per_run, "issues")),
        "comment.add" => Some((limits.comments_per_run, "comments")),
        _ => None,
    };
    if let Some((limit, what)) = per_operation
        && tenant
            .count_run_writes(run, Some(operation))
            .await
            .map_err(internal)?
            >= limit
    {
        return Err(Error::rate_limited(
            format!(
                "this run has written {limit} {what}, the most one run may; end the run with \
                 run_report and say in its note what is left, and the next run starts a new count"
            ),
            0,
        ));
    }
    if tenant.count_run_writes(run, None).await.map_err(internal)? >= limits.writes_per_run {
        return Err(Error::rate_limited(
            format!(
                "this run has made {} writing calls, the most one run may; end the run with \
                 run_report and say in its note what is left",
                limits.writes_per_run
            ),
            0,
        ));
    }
    let now = OffsetDateTime::now_utc();
    let (count, oldest) = tenant
        .count_team_writes(team, now - Duration::HOUR)
        .await
        .map_err(internal)?;
    if count >= limits.writes_per_team_hour {
        let retry = oldest.map_or(Duration::HOUR, |oldest| oldest + Duration::HOUR - now);
        let seconds = u64::try_from(retry.whole_seconds().max(1)).unwrap_or(1);
        return Err(Error::rate_limited(
            format!(
                "the team has made {} writing calls in the last hour, the most it may; try again \
                 in {} minutes, or end the run with run_report",
                limits.writes_per_team_hour,
                seconds.div_ceil(60)
            ),
            seconds,
        ));
    }
    Ok(())
}

impl Platform {
    /// Answer toolset calls by routing them to operations as the calling team, and harness
    /// permission prompts with approvals.
    pub fn serve_toolset(self: &std::sync::Arc<Self>) {
        self.runs()
            .set_tool_handler(std::sync::Arc::new(ToolRouter {
                platform: std::sync::Arc::downgrade(self),
            }));
        self.serve_approvals();
    }

    /// Runs a toolset call as the team agent that made it: the run's team, the agent the worker
    /// named, and the run's responsible member.
    pub async fn route_tool_call(&self, call: &ToolCallRequest) -> Result<Value> {
        let def = self
            .registry()
            .definitions()
            .find(|def| def.exposure.mcp_injected && def.tool_name() == call.tool)
            .ok_or_else(|| {
                Error::not_found(format!("there is no tool {} for this team", call.tool))
            })?;
        let principal = self.team_principal(call).await?;
        self.call_tool(principal, def.name, call.arguments.clone(), &call.call_id)
            .await
    }

    async fn team_principal(&self, call: &ToolCallRequest) -> Result<Principal> {
        let mut tenant = self.tenant(call.org_id.uuid()).await?;
        let run = tenant
            .get_run(call.run_id.uuid())
            .await
            .map_err(internal)?
            .filter(|run| run.issue_id == call.issue_id.uuid())
            .ok_or_else(|| Error::forbidden("this run does not exist"))?;
        let agents = tenant
            .list_agents(&[run.team_id], false)
            .await
            .map_err(internal)?;
        let agent = agents
            .iter()
            .find(|agent| {
                if call.agent.is_empty() || call.agent == LEAD {
                    agent.kind == "lead"
                } else {
                    agent.handle == call.agent
                }
            })
            .ok_or_else(|| {
                Error::forbidden(format!(
                    "{} is not an agent of this team's roster",
                    call.agent
                ))
            })?;
        let member = tenant
            .member_by_id(run.responsible_member_id)
            .await
            .map_err(internal)?
            .ok_or_else(|| {
                Error::forbidden("the member this run acts for is no longer in the organization")
            })?;
        let (groups, projects, teams) = team_bounds(&mut tenant, run.team_id).await?;
        tenant.commit().await.map_err(internal)?;
        let lead = agent.kind == "lead";
        Ok(Principal::Team(Box::new(TeamCaller {
            org_id: call.org_id,
            team_id: TeamId::from_uuid(run.team_id),
            agent_id: AgentId::from_uuid(agent.id),
            agent: agent.handle.clone(),
            lead,
            extra_tools: if lead {
                Vec::new()
            } else {
                agent.tools.clone().unwrap_or_default()
            },
            run_id: call.run_id,
            attempt: call.attempt,
            issue_id: call.issue_id,
            member_id: MemberId::from_uuid(member.id),
            groups,
            projects,
            teams,
        })))
    }
}

/// What bounds a team's calls, whoever it acts for: the capability groups it holds, and its own
/// sight (its team and project and the teams above it with theirs), never a person's role or
/// private reach.
pub(crate) async fn team_bounds(
    tenant: &mut Tenant,
    team_id: uuid::Uuid,
) -> Result<(Vec<String>, Vec<ProjectId>, Vec<TeamId>)> {
    let team = tenant
        .get_team(team_id, &Sight::all())
        .await
        .map_err(internal)?
        .ok_or_else(|| Error::forbidden("this team does not exist"))?;
    let grants = tenant.team_grants(&[team_id]).await.map_err(internal)?;
    let groups = team_groups(
        &team.repo_access,
        grants.into_iter().map(|grant| grant.capability),
    );
    let sight = tenant.team_sight(team_id).await.map_err(internal)?;
    Ok((
        groups.into_iter().collect(),
        sight
            .projects
            .into_iter()
            .map(ProjectId::from_uuid)
            .collect(),
        sight.teams.into_iter().map(TeamId::from_uuid).collect(),
    ))
}

/// Routes toolset calls to the registry (section 9.3). Holds the platform weakly: the platform
/// owns the run service that owns this handler.
struct ToolRouter {
    platform: Weak<Platform>,
}

#[async_trait]
impl ToolCallHandler for ToolRouter {
    async fn answer(&self, call: &ToolCallRequest) -> ToolAnswer {
        let Some(platform) = self.platform.upgrade() else {
            return error_answer(&Error::internal("the platform is stopping"));
        };
        match platform.route_tool_call(call).await {
            Ok(output) => ToolAnswer {
                is_error: false,
                content: json!([{
                    "type": "text",
                    "text": serde_json::to_string_pretty(&output).unwrap_or_default(),
                }]),
                retryable: false,
            },
            Err(error) => error_answer(&error),
        }
    }
}

/// An error as the agent reads it: the stable code, and a message that says what to do.
fn error_answer(error: &Error) -> ToolAnswer {
    let retryable = match error.code {
        ErrorCode::Internal | ErrorCode::TryAgain => true,
        ErrorCode::RateLimited => error.retry_after.is_some_and(|seconds| seconds > 0),
        _ => false,
    };
    let message = if error.code == ErrorCode::Internal {
        "the platform failed to answer; call the tool again in a minute".to_owned()
    } else {
        error.message.clone()
    };
    ToolAnswer {
        is_error: true,
        content: json!([{ "type": "text", "text": format!("{}: {message}", error.code) }]),
        retryable,
    }
}
