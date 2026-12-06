//! Guardrails (architecture sections 3.8, 9.5, and 9.12, ADR-0037): which of a team's calls a
//! gate stops, the self-escalation check that refuses a team raising its own permissions, the
//! calls stored for a person's approval, and harness permission prompts that reach the
//! platform. Gates bind teams only; a person's own call is never gated.

use std::sync::Weak;

use async_trait::async_trait;
use gremlet_core::id::{AgentId, ApprovalId, IssueId, MemberId, OrganizationId, TeamId};
use gremlet_core::model::{ApprovalState, Gate, GateMode, GateScope, RepoAccess, WaitKind};
use gremlet_core::principal::TeamCaller;
use gremlet_core::{Error, Result};
use gremlet_db::{ApprovalRow, NewApproval, Tenant};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use crate::isolation::Step;
use crate::notifications;
use crate::operation::{Audience, Change, ChangeKind, Cx, OperationDef};
use crate::ops::{Approval, ApprovalRequired, approval_change};
use crate::orchestration::{WaitSpec, insert_wait, resolve_waits_on};
use crate::platform::{Platform, internal};
use crate::runs::{PermissionAnswer, PermissionHandler, PermissionPrompt};
use crate::toolset::team_groups;
use gremlet_db::Sight;

/// The operation a team calls to store a call for approval itself.
pub(crate) const ASK_APPROVAL: &str = "ask.approval";

/// How long a pending approval waits for its decision: after it, the call never runs.
pub(crate) const APPROVAL_LIFETIME: Duration = Duration::days(7);

/// How long an approved call may wait to run before a sweep runs it: a restart interrupted it.
const APPROVED_GRACE: Duration = Duration::minutes(1);

const SUMMARY_MAX_CHARS: usize = 1000;
const BATCH: i64 = 100;

/// The gate a team's call falls under, by its operation and input. What stays inside the
/// team's work (issues, comments, waits, its workspace) has none: default autonomy (GOV-10).
pub(crate) fn gate_of(operation: &str, input: &Value) -> Option<Gate> {
    match operation {
        "team.create" => Some(Gate::Hire),
        "pull_request.merge" => Some(Gate::Merge),
        "rule.upsert" | "rule.archive" | "rule.rollback" => Some(Gate::ContextChange),
        "team.update" if changes_permissions(input) => Some(Gate::PermissionChange),
        "team.archive" | "project.archive" | "agent.archive" | "project_repository.remove" => {
            Some(Gate::Delete)
        }
        _ => None,
    }
}

/// Fields of a team that bound what it may do.
const PERMISSION_FIELDS: &[&str] = &["grants", "repo_access", "responsible_member_id"];

/// Fields a team may never change on itself (section 9.5, rule 3).
const OWN_FIELDS: &[&str] = &[
    "grants",
    "repo_access",
    "repositories",
    "responsible_member_id",
    "harness",
    "harness_version_pin",
    "target_worker_id",
    "target_pool",
];

/// Fields of another team that a team changes only through a request a person approves
/// (US-18.5): what bounds the team's permissions, its harness, and where its runs go.
const OTHER_TEAM_FIELDS: &[&str] = &[
    "grants",
    "repo_access",
    "responsible_member_id",
    "harness",
    "harness_version_pin",
    "target_worker_id",
    "target_pool",
];

/// Why a team's own call is refused when only a person makes the change, or None (US-18.5):
/// another team's grants, harness, or worker target, and any team's reporting line, its own
/// included, since a team that leaves its managing team leaves that team's pause, reassignment
/// and dismissal. The team asks for approval instead, and the change runs once a person
/// approves it.
pub(crate) fn change_only_a_person_makes(
    caller: &TeamCaller,
    operation: &str,
    input: &Value,
) -> Option<String> {
    let target = input
        .get("team_id")
        .and_then(Value::as_str)?
        .parse::<TeamId>()
        .ok()?;
    let refused = match operation {
        "team.update" => {
            target != caller.team_id
                && OTHER_TEAM_FIELDS
                    .iter()
                    .any(|field| input.get(field).is_some())
        }
        "team.move" => true,
        _ => false,
    };
    refused.then(|| {
        "a team cannot change another team's grants, repository access, member, harness, or \
         worker target, or move a team, by its own call: ask for approval, and the change runs \
         once a person approves it"
            .to_owned()
    })
}

fn changes_permissions(input: &Value) -> bool {
    PERMISSION_FIELDS
        .iter()
        .any(|field| input.get(field).is_some_and(|value| !value.is_null()))
}

/// Whether an approved call makes a change only a person makes (US-18.5): another team's grants,
/// repository access, member, harness, or worker target, or a team's reporting line. Only an
/// owner or admin approves it, whatever the requesting team holds (section 9.5).
pub(crate) fn grants_permissions(operation: &str, input: &Value) -> bool {
    match operation {
        "team.update" => OTHER_TEAM_FIELDS
            .iter()
            .any(|field| input.get(field).is_some()),
        "team.move" => true,
        _ => false,
    }
}

/// Whether a gate stops this team's calls: its own setting, else its project's, else the
/// organization's; on without one. The merge gate is the exception (GOV-5): only a project's
/// rule lets a merge go without a person, so an off that a team or the organization holds is
/// passed over, while an on at any scope still stops the call.
pub(crate) async fn gate_on(tenant: &mut Tenant, team: Uuid, gate: Gate) -> Result<bool> {
    if gate == Gate::ContextChange {
        return Ok(true);
    }
    let modes = tenant
        .gate_modes(team, gate.as_str())
        .await
        .map_err(internal)?;
    let off = GateMode::Off.as_str();
    let effective = modes
        .iter()
        .find(|(scope, mode)| !off_only_a_project_sets(gate, scope) || mode != off);
    Ok(effective.is_none_or(|(_, mode)| mode != off))
}

/// Whether turning `gate` off is not for `scope` to do: the merge gate, anywhere but on a
/// project (GOV-5).
pub(crate) fn off_only_a_project_sets(gate: Gate, scope: &str) -> bool {
    gate == Gate::Merge && scope != GateScope::Project.as_str()
}

/// JSON with object keys sorted and no spaces: two equal values have one text.
pub(crate) fn canonical(value: &Value) -> String {
    match value {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            let fields: Vec<String> = keys
                .into_iter()
                .map(|key| format!("{}:{}", Value::String(key.clone()), canonical(&map[key])))
                .collect();
            format!("{{{}}}", fields.join(","))
        }
        Value::Array(items) => {
            let items: Vec<String> = items.iter().map(canonical).collect();
            format!("[{}]", items.join(","))
        }
        other => other.to_string(),
    }
}

/// SHA-256, as 64 lowercase hex digits.
pub(crate) fn digest(text: &str) -> String {
    Sha256::digest(text.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn access_rank(access: &str) -> u8 {
    match access.parse::<RepoAccess>() {
        Ok(RepoAccess::Write) => 2,
        Ok(RepoAccess::Read) => 1,
        _ => 0,
    }
}

/// Whether `ancestor` is above `team` in the org chart.
async fn above(tenant: &mut Tenant, ancestor: Uuid, team: Uuid) -> Result<bool> {
    let mut current = team;
    for _ in 0..64 {
        let Some(row) = tenant
            .get_team(current, &Sight::all())
            .await
            .map_err(internal)?
        else {
            return Ok(false);
        };
        match row.parent_team_id {
            Some(parent) if parent == ancestor => return Ok(true),
            Some(parent) => current = parent,
            None => return Ok(false),
        }
    }
    Ok(false)
}

/// The self-escalation check (MCP-5, section 9.5): a team may not raise its own permissions,
/// directly or through a team it controls, may not change a team above it, and may not ask for
/// approval to. Returns why a call is refused, or None. Budgets have no operation yet; their
/// rule joins here when they do.
pub(crate) async fn escalation(
    tenant: &mut Tenant,
    caller: &TeamCaller,
    operation: &str,
    input: &Value,
) -> Result<Option<String>> {
    let target = match operation {
        "team.create" => None,
        "team.update" | "team.move" | "team.archive" | "agent.add" => Some(
            input
                .get("team_id")
                .and_then(Value::as_str)
                .and_then(|id| id.parse::<TeamId>().ok())
                .map(TeamId::uuid),
        ),
        "agent.update" | "agent.archive" => {
            let agent = input
                .get("agent_id")
                .and_then(Value::as_str)
                .and_then(|id| id.parse::<AgentId>().ok());
            let team = match agent {
                Some(agent) => tenant
                    .get_agent(agent.uuid(), &Sight::all())
                    .await
                    .map_err(internal)?
                    .map(|row| row.team_id),
                None => None,
            };
            Some(team)
        }
        _ => return Ok(None),
    };
    let own = caller.team_id.uuid();
    if let Some(Some(target)) = target
        && above(tenant, target, own).await?
    {
        return Ok(Some(
            "a team cannot change a team above it, its agents, or its place in the org chart, \
             and cannot ask for approval to: a person changes them"
                .to_owned(),
        ));
    }
    if operation != "team.update" && operation != "team.create" {
        return Ok(None);
    }
    if target == Some(Some(own)) && OWN_FIELDS.iter().any(|field| input.get(field).is_some()) {
        return Ok(Some(
            "a team cannot change its own grants, repository access, the member it acts for, \
             its harness, or its worker target, and cannot ask for approval to: a person \
             changes them"
                .to_owned(),
        ));
    }
    if !changes_permissions(input) {
        return Ok(None);
    }
    if let Some(member) = input.get("responsible_member_id").and_then(Value::as_str)
        && member.parse::<MemberId>().ok() != Some(caller.member_id)
    {
        return Ok(Some(
            "a team cannot put another team under a different member's permission: only the \
             member it acts for, or a person, can"
                .to_owned(),
        ));
    }
    let own_access = tenant
        .get_team(own, &Sight::all())
        .await
        .map_err(internal)?
        .map(|team| team.repo_access)
        .unwrap_or_default();
    let held = team_groups(
        &own_access,
        tenant
            .team_grants(&[own])
            .await
            .map_err(internal)?
            .into_iter()
            .map(|grant| grant.capability),
    );
    if let Some(grants) = input.get("grants").and_then(Value::as_array) {
        for grant in grants {
            let capability = grant
                .get("capability")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if !held.contains(capability) {
                return Ok(Some(format!(
                    "a team cannot give a grant it does not hold: {capability}"
                )));
            }
        }
    }
    if let Some(access) = input.get("repo_access").and_then(Value::as_str) {
        let mine = tenant
            .get_team(own, &Sight::all())
            .await
            .map_err(internal)?
            .map(|team| team.repo_access)
            .unwrap_or_default();
        if access_rank(access) > access_rank(&mine) {
            return Ok(Some(format!(
                "a team cannot give more repository access than its own ({mine})"
            )));
        }
    }
    Ok(None)
}

/// A team's call to store for approval.
pub(crate) struct CallRequest {
    pub def: OperationDef,
    pub input: Value,
    /// What the team said the call does; a gated call is described by its operation.
    pub summary: Option<String>,
    pub gate: Option<Gate>,
    pub definition_hash: String,
    /// What the call changes as it stands now, for the person's diff.
    pub base: Option<Value>,
    /// Who decides it, when not the issue's responsible member: a hiring policy's approver.
    pub approver: Option<MemberId>,
}

fn truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let mut cut: String = text.chars().take(max.saturating_sub(1)).collect();
    cut.push('…');
    cut
}

/// Stores a call for approval with the wait it holds, or finds the same call already pending,
/// and returns what the team reads.
pub(crate) async fn request_approval(
    cx: &mut Cx,
    caller: &TeamCaller,
    request: CallRequest,
) -> Result<Value> {
    let summary = match request.summary.as_deref().map(str::trim) {
        Some("") => return Err(Error::invalid_input("summary must not be empty")),
        Some(summary) => truncate(summary, SUMMARY_MAX_CHARS),
        None => truncate(
            &format!("{} {}", request.def.name, canonical(&request.input)),
            SUMMARY_MAX_CHARS,
        ),
    };
    let arguments_hash = digest(&canonical(&request.input));
    let (row, created) = cx
        .tenant()
        .insert_approval(&NewApproval {
            id: ApprovalId::new().uuid(),
            issue_id: caller.issue_id.uuid(),
            run_id: Some(caller.run_id.uuid()),
            requested_by_team_id: caller.team_id.uuid(),
            requested_by_agent_id: Some(caller.agent_id.uuid()),
            requested_by_agent: &caller.agent,
            gate: request.gate.map(Gate::as_str),
            operation: request.def.name,
            arguments: &request.input,
            arguments_hash: &arguments_hash,
            definition_hash: &request.definition_hash,
            summary: &summary,
            expires_at: OffsetDateTime::now_utc() + APPROVAL_LIFETIME,
            base: request.base.as_ref(),
            approver_member_id: request.approver.map(MemberId::uuid),
        })
        .await
        .map_err(internal)?;
    let id = ApprovalId::from_uuid(row.id);
    if created {
        hold_wait(&mut cx.tenant, &row, &mut cx.changes).await?;
    }
    cx.changed(approval_change(
        row.clone(),
        if created {
            ChangeKind::Created
        } else {
            ChangeKind::Updated
        },
    )?);
    let approver = row.approver_member_id;
    let approval = Approval::from_row(row, None)?;
    let next = if created && approver.is_some() {
        "Stored for the hiring policy's approver to approve. End your turn now: the issue wakes \
         with the decision, and an approved call runs once, exactly as stored, as this team."
    } else if created {
        "Stored for the issue's responsible member to approve. End your turn now: the issue \
         wakes with the decision, and an approved call runs once, exactly as stored, as this \
         team."
    } else {
        "The same call is already waiting for approval; no second request was made. End your \
         turn now."
    };
    serde_json::to_value(ApprovalRequired {
        status: "approval_required".to_owned(),
        approval_id: id,
        approval,
        next: next.to_owned(),
    })
    .map_err(internal)
}

/// The wait a new approval holds on its issue, so the run ends needing a person, and the card
/// for the person who decides.
async fn hold_wait(
    tenant: &mut Tenant,
    row: &ApprovalRow,
    changes: &mut Vec<Change>,
) -> Result<()> {
    let wait = insert_wait(
        tenant,
        &WaitSpec {
            issue_id: IssueId::from_uuid(row.issue_id),
            kind: WaitKind::Approval,
            created_by_run_id: row.run_id.map(gremlet_core::id::RunId::from_uuid),
            waited_issue_id: None,
            reference: Some(ApprovalId::from_uuid(row.id).to_string()),
            note: Some(
                truncate(&row.summary, 200)
                    .lines()
                    .next()
                    .unwrap_or_default()
                    .to_owned(),
            ),
            due_at: None,
            max_age: Some(APPROVAL_LIFETIME + Duration::HOUR),
        },
    )
    .await?;
    let wait = crate::ops::Wait::from_row(wait)?;
    changes.push(Change::new(
        "wait",
        wait.id.uuid(),
        ChangeKind::Created,
        "approval wait",
        &wait,
        Audience::issue(wait.issue_id),
    )?);
    notifications::approval_raised(tenant, changes, row).await
}

/// Wakes an approval's issue with how it ended.
pub(crate) async fn settle(tenant: &mut Tenant, row: &ApprovalRow, detail: Value) -> Result<()> {
    let id = ApprovalId::from_uuid(row.id);
    let mut payload = json!({ "approval_id": id, "state": row.state });
    if let (Value::Object(payload), Value::Object(detail)) = (&mut payload, detail) {
        payload.extend(detail);
    }
    resolve_waits_on(
        tenant,
        WaitKind::Approval,
        None,
        Some(&id.to_string()),
        payload,
    )
    .await?;
    Ok(())
}

/// What the agent reads when a prompt waits for a person.
fn denied_prompt(summary: &str, id: ApprovalId) -> String {
    format!(
        "A person must approve this before it runs: {summary}. It is stored as approval {id} \
         for the issue's responsible member. Do not try another tool or command to get the same \
         result. End your turn now: the issue wakes when they decide, and if they approve, this \
         exact call is allowed once when you make it again."
    )
}

/// Decides harness permission prompts that reach the platform (section 3.8): an approved call
/// is allowed once, an identical pending one adds no second card, and anything else is stored
/// for approval and denied with what to do.
struct ApprovalPermissions {
    platform: Weak<Platform>,
}

#[async_trait]
impl PermissionHandler for ApprovalPermissions {
    async fn decide(&self, prompt: &PermissionPrompt) -> PermissionAnswer {
        let failed = || PermissionAnswer {
            allow: false,
            message: "The platform could not record this request for approval. Do not try \
                another way to do this; end your turn and say what you needed in your report."
                .to_owned(),
            decided_by: "default".to_owned(),
            rule: None,
            approval_id: None,
        };
        let Some(platform) = self.platform.upgrade() else {
            return failed();
        };
        match platform.decide_prompt(prompt).await {
            Ok(answer) => answer,
            Err(error) => {
                tracing::error!(%error, request_id = %prompt.request_id, "could not decide a permission prompt");
                failed()
            }
        }
    }
}

impl Platform {
    /// Answer harness permission prompts with approvals instead of denying them all.
    pub(crate) fn serve_approvals(self: &std::sync::Arc<Self>) {
        self.runs()
            .set_permission_handler(std::sync::Arc::new(ApprovalPermissions {
                platform: std::sync::Arc::downgrade(self),
            }));
    }

    async fn decide_prompt(&self, prompt: &PermissionPrompt) -> Result<PermissionAnswer> {
        self.in_work(prompt.org_id, async |work| {
            let run = work
                .tenant
                .get_run(prompt.run_id.uuid())
                .await
                .map_err(internal)?
                .ok_or_else(|| Error::not_found("the run of this prompt is gone"))?;
            if !gate_on(&mut work.tenant, run.team_id, Gate::HarnessPermission).await? {
                return Ok(PermissionAnswer {
                    allow: true,
                    message: "Allowed: harness prompts are not gated for this team.".to_owned(),
                    decided_by: "rule".to_owned(),
                    rule: Some("harness_permission_gate_off".to_owned()),
                    approval_id: None,
                });
            }
            let arguments_hash = digest(&canonical(&prompt.input));
            let issue = prompt.issue_id.uuid();
            if let Some(used) = work
                .tenant
                .use_approved_prompt(issue, &prompt.tool, &arguments_hash)
                .await
                .map_err(internal)?
            {
                let decider = used
                    .decided_by_member_id
                    .map(|member| MemberId::from_uuid(member).to_string())
                    .unwrap_or_default();
                let id = ApprovalId::from_uuid(used.id);
                work.changes
                    .push(approval_change(used, ChangeKind::Updated)?);
                return Ok(PermissionAnswer {
                    allow: true,
                    message: format!(
                        "Allowed once: a person approved this exact call (approval {id})."
                    ),
                    decided_by: decider,
                    rule: None,
                    approval_id: Some(id.to_string()),
                });
            }
            let team = work
                .tenant
                .get_team(run.team_id, &Sight::all())
                .await
                .map_err(internal)?
                .ok_or_else(|| internal("a run's team is gone"))?;
            let summary = truncate(
                &format!("{} {}", prompt.tool, canonical(&prompt.input)),
                SUMMARY_MAX_CHARS,
            );
            let agent = if prompt.agent.is_empty() {
                "lead"
            } else {
                prompt.agent.as_str()
            };
            let (row, created) = work
                .tenant
                .insert_approval(&NewApproval {
                    id: ApprovalId::new().uuid(),
                    issue_id: issue,
                    run_id: Some(run.id),
                    requested_by_team_id: run.team_id,
                    requested_by_agent_id: None,
                    requested_by_agent: agent,
                    gate: Some(Gate::HarnessPermission.as_str()),
                    operation: &prompt.tool,
                    arguments: &prompt.input,
                    arguments_hash: &arguments_hash,
                    definition_hash: &digest(&format!("{}:{}", team.harness, prompt.tool)),
                    summary: &summary,
                    expires_at: OffsetDateTime::now_utc() + APPROVAL_LIFETIME,
                    base: None,
                    approver_member_id: None,
                })
                .await
                .map_err(internal)?;
            let id = ApprovalId::from_uuid(row.id);
            if created {
                hold_wait(&mut work.tenant, &row, &mut work.changes).await?;
                work.changes
                    .push(approval_change(row.clone(), ChangeKind::Created)?);
            }
            Ok(PermissionAnswer {
                allow: false,
                message: denied_prompt(&row.summary, id),
                decided_by: "gate".to_owned(),
                rule: None,
                approval_id: Some(id.to_string()),
            })
        })
        .await
    }

    /// Expires the pending approvals whose time is up, waking their issues, and runs approved
    /// calls a restart interrupted.
    pub async fn sweep_approvals(&self, org: OrganizationId) -> Result<usize> {
        let (expired, stranded) = self
            .in_work(org, async |work| {
                let due = work
                    .tenant
                    .lock_expired_approvals(&self.backing_off(org, Step::Approvals), BATCH)
                    .await
                    .map_err(internal)?;
                let mut expired = 0;
                for id in due {
                    let done = self
                        .item(org, work, Step::Approvals, id, async |work| {
                            let Some(row) =
                                work.tenant.expire_approval(id).await.map_err(internal)?
                            else {
                                return Ok(false);
                            };
                            settle(&mut work.tenant, &row, json!({})).await?;
                            notifications::resolve(
                                &mut work.tenant,
                                &mut work.changes,
                                &notifications::approval_reference(row.id),
                                None,
                                None,
                            )
                            .await?;
                            work.changes
                                .push(approval_change(row, ChangeKind::Updated)?);
                            Ok(true)
                        })
                        .await?;
                    expired += usize::from(done == Some(true));
                }
                let stranded = work
                    .tenant
                    .approved_calls(
                        OffsetDateTime::now_utc() - APPROVED_GRACE,
                        &self.backing_off(org, Step::Approvals),
                        BATCH,
                    )
                    .await
                    .map_err(internal)?;
                Ok((expired, stranded))
            })
            .await?;
        for id in stranded {
            self.own_item(org, Step::Approvals, id, async || {
                self.run_approved(org, ApprovalId::from_uuid(id)).await
            })
            .await;
        }
        Ok(expired)
    }
}

/// Whether an approval is a decided call the platform should now run.
pub(crate) fn runs_now(approval: &Value) -> Option<ApprovalId> {
    let approved =
        approval.get("state").and_then(Value::as_str) == Some(ApprovalState::Approved.as_str());
    let harness =
        approval.get("gate").and_then(Value::as_str) == Some(Gate::HarnessPermission.as_str());
    if !approved || harness {
        return None;
    }
    approval.get("id")?.as_str()?.parse().ok()
}
