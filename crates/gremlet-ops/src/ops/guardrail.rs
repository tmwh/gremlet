//! Asks, approvals, and gates (ISS-9, GOV-3, GOV-10, MCP-5, SEC-1; architecture sections 3.8,
//! 9.5, and 9.12). A team asks the issue's responsible member a question, for a secret, or for
//! a manual step, and asks for approval of a call; each ask holds a wait, so the run ends
//! needing a person and the answer wakes the issue. A call under a gate that is on is stored
//! instead of run, and runs once, unchanged, when the responsible member approves it. Gates
//! are set by people, per organization, project, and team; the most specific setting wins.

use std::collections::HashMap;

use gremlet_core::id::{ApprovalId, AskId, IssueId, MemberId, ProjectId, RunId, TeamId};
use gremlet_core::model::{
    ApprovalState, AskKind, AskState, Gate, GateMode, GateScope, Role, WaitKind,
};
use gremlet_core::timestamp::Timestamp;
use gremlet_core::{Error, Result};
use gremlet_db::{
    ApprovalFilter, ApprovalRow, AskRow, GatePolicyRow, GuardFilter, NewAsk, NewGatePolicy,
    SecretScope,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use time::OffsetDateTime;
use uuid::Uuid;

use super::issue::find_row;
use super::orchestration::Wait;
use super::secret::{SecretValueInput, check_name, store};
use super::structure::{decode_cursor, encode_cursor, managers_only, optional, required, sight};
use super::toolset::{caller, note, team_only};
use super::worker::limit;
use crate::notifications;
use crate::operation::{
    Audience, Capability, Change, ChangeKind, Cx, Decision, Effect, Exposure, HttpBinding,
    Operation, OperationDef,
};
use crate::orchestration::{WaitSpec, cancel_wait, insert_wait, resolve_waits_on};
use crate::platform::internal;

/// Served only to the agents of a run, through the injected toolset.
const TEAMS: Exposure = Exposure {
    api: false,
    mcp_remote: false,
    mcp_injected: true,
    cli: false,
};

/// Read by people on every surface but a run's toolset.
const PEOPLE: Exposure = Exposure {
    api: true,
    mcp_remote: true,
    mcp_injected: false,
    cli: true,
};

/// Done by a person only: never by a team, and never by an agent holding a person's token.
const PERSON_ONLY: Exposure = Exposure {
    api: true,
    mcp_remote: false,
    mcp_injected: false,
    cli: true,
};

const PROMPT_MAX_CHARS: usize = 4000;
const OPTIONS_MAX: usize = 10;
const LABEL_MAX_CHARS: usize = 200;
const EFFECT_MAX_CHARS: usize = 500;
const COMMAND_MAX_CHARS: usize = 4000;
const TEXT_MAX_CHARS: usize = 4000;
const DECISION_NOTE_MAX_CHARS: usize = 2000;

/// How the responsible member is changed, which a disabled ask or approval card offers.
const TAKE_OVER: &str = "issue.update with responsible_member_id";

/// Who looks at an ask or an approval: a member, or nobody in particular (a team, or the
/// change feed).
type Viewer = Option<(MemberId, Role)>;

fn viewer(cx: &Cx) -> Viewer {
    match cx.principal().team() {
        Some(_) => None,
        None => Some((cx.principal().member_id(), cx.principal().role())),
    }
}

/// Whether the viewer may act on an open ask or approval of an issue, and why not.
fn may_act(viewer: Viewer, responsible: Uuid, what: &str) -> (bool, Option<String>) {
    match viewer {
        Some((member, _)) if member.uuid() == responsible => (true, None),
        Some((_, Role::Owner | Role::Admin)) => (
            false,
            Some(format!(
                "Only the issue's responsible member {what}. Take the issue over with {TAKE_OVER} \
                 to do it yourself."
            )),
        ),
        _ => (
            false,
            Some(format!(
                "Only the issue's responsible member {what}. An owner or admin can take the issue \
                 over with {TAKE_OVER}."
            )),
        ),
    }
}

/// Whether the viewer decides this approval: the hiring policy's approver when it names one,
/// otherwise the issue's responsible member. When that member is deactivated, any owner or admin.
fn may_decide(viewer: Viewer, row: &ApprovalRow) -> (bool, Option<String>) {
    if row.decider_deactivated && matches!(viewer, Some((_, Role::Owner | Role::Admin))) {
        return (true, None);
    }
    match (row.approver_member_id, viewer) {
        (None, _) => may_act(viewer, row.responsible_member_id, "decides its approvals"),
        (Some(approver), Some((member, _))) if member.uuid() == approver => (true, None),
        (Some(_), _) => (
            false,
            Some("Only the hiring policy's approver decides this approval.".to_owned()),
        ),
    }
}

/// One answer a question offers, and what choosing it will do.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AskOption {
    /// The answer, as the person sees it on its button, 1 to 200 characters.
    pub label: String,
    /// What the team will do if this is chosen, 1 to 500 characters.
    pub effect: String,
}

/// A question, a secret, or a manual step a team asked a person.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Ask {
    /// The ask's identifier.
    pub id: AskId,
    /// The issue it was asked on.
    pub issue_id: IssueId,
    /// The run that asked.
    pub run_id: Option<RunId>,
    /// What is asked for.
    pub kind: AskKind,
    /// What the team asks, in Markdown.
    pub prompt: String,
    /// For a question: the answers it offers, each with what it will do. Empty for a free
    /// answer.
    pub options: Vec<AskOption>,
    /// For a secret: the name it is stored under, as a secret of the issue.
    pub secret_name: Option<String>,
    /// For a manual step: the command to run, if there is one.
    pub command: Option<String>,
    /// Where the ask is.
    pub state: AskState,
    /// The answer: the choice and text, that a secret was stored, or that the step is done. A
    /// secret's value is never in it.
    pub answer: Option<Value>,
    /// The member who may answer: the issue's responsible member.
    pub answerable_by_member_id: MemberId,
    /// Whether the caller may answer it now.
    pub can_answer: bool,
    /// Why the caller may not answer it, naming what would let them.
    pub cannot_answer_reason: Option<String>,
    /// Who answered.
    pub answered_by_member_id: Option<MemberId>,
    /// When it was answered.
    pub answered_at: Option<Timestamp>,
    /// The ask that replaced this withdrawn one.
    pub replaced_by_ask_id: Option<AskId>,
    /// When it was asked.
    pub created_at: Timestamp,
}

impl Ask {
    fn from_row(row: AskRow, viewer: Viewer) -> Result<Self> {
        let state: AskState = row.state.parse().map_err(internal)?;
        let (can_answer, cannot_answer_reason) = match state {
            AskState::Open => may_act(viewer, row.responsible_member_id, "answers its asks"),
            AskState::Answered => (false, Some("This ask is answered.".to_owned())),
            AskState::Withdrawn => (false, Some("The team withdrew this ask.".to_owned())),
        };
        Ok(Self {
            id: AskId::from_uuid(row.id),
            issue_id: IssueId::from_uuid(row.issue_id),
            run_id: row.run_id.map(RunId::from_uuid),
            kind: row.kind.parse().map_err(internal)?,
            prompt: row.prompt,
            options: serde_json::from_value(row.options).map_err(internal)?,
            secret_name: row.secret_name,
            command: row.command,
            state,
            answer: row.answer,
            answerable_by_member_id: MemberId::from_uuid(row.responsible_member_id),
            can_answer,
            cannot_answer_reason,
            answered_by_member_id: row.answered_by_member_id.map(MemberId::from_uuid),
            answered_at: row.answered_at.map(Into::into),
            replaced_by_ask_id: row.replaced_by_ask_id.map(AskId::from_uuid),
            created_at: row.created_at.into(),
        })
    }

    fn change(&self, kind: ChangeKind) -> Result<Change> {
        let mut seen = self.clone();
        let (can, reason) = match self.state {
            AskState::Open => may_act(
                None,
                self.answerable_by_member_id.uuid(),
                "answers its asks",
            ),
            _ => (self.can_answer, self.cannot_answer_reason.clone()),
        };
        seen.can_answer = can;
        seen.cannot_answer_reason = reason;
        Change::new(
            "ask",
            self.id.uuid(),
            kind,
            format!("{} ask", self.kind),
            &seen,
            Audience::issue(self.issue_id),
        )
    }
}

/// A call a team made under a gate, or a harness prompt, stored until a person decides.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Approval {
    /// The approval's identifier.
    pub id: ApprovalId,
    /// The issue it was asked on.
    pub issue_id: IssueId,
    /// The run that made the call.
    pub run_id: Option<RunId>,
    /// The team that made the call, and as which it runs when approved.
    pub requested_by_team_id: TeamId,
    /// The agent of the team that made the call.
    pub requested_by_agent: String,
    /// The gate that stopped the call. Null when the team asked for approval itself.
    pub gate: Option<Gate>,
    /// The operation called, such as team.create, or the harness tool prompted for.
    pub operation: String,
    /// The exact arguments, which run unchanged.
    pub arguments: Value,
    /// The SHA-256 of the arguments in canonical form: approval covers this call only.
    pub arguments_hash: String,
    /// What the call does, in a sentence.
    pub summary: String,
    /// Where the approval is.
    pub state: ApprovalState,
    /// When a pending approval expires: after it, the call never runs.
    pub expires_at: Timestamp,
    /// The member who may decide: the hiring policy's approver for a hire it names one for,
    /// otherwise the issue's responsible member.
    pub decidable_by_member_id: MemberId,
    /// Whether the caller may decide it now.
    pub can_decide: bool,
    /// Why the caller may not decide it, naming what would let them.
    pub cannot_decide_reason: Option<String>,
    /// Who decided.
    pub decided_by_member_id: Option<MemberId>,
    /// When it was decided.
    pub decided_at: Option<Timestamp>,
    /// What the person who decided said.
    pub note: Option<String>,
    /// What the call returned when it ran, or the error it failed with.
    pub result: Option<Value>,
    /// For a team's change to a rule (gate context_change): `{rule_id, version}`, the rule
    /// and its current version when the call was stored, to show the stored call as a diff
    /// against it with rule.get. Null when the rule did not exist yet, and for other calls.
    pub base: Option<Value>,
    /// When it was asked.
    pub created_at: Timestamp,
}

impl Approval {
    pub(crate) fn from_row(row: ApprovalRow, viewer: Viewer) -> Result<Self> {
        let state: ApprovalState = row.state.parse().map_err(internal)?;
        let (can_decide, cannot_decide_reason) = match state {
            ApprovalState::Pending if row.expires_at <= OffsetDateTime::now_utc() => (
                false,
                Some("This approval expired; the call will not run.".to_owned()),
            ),
            ApprovalState::Pending => may_decide(viewer, &row),
            ApprovalState::Expired => (
                false,
                Some("This approval expired; the call will not run.".to_owned()),
            ),
            _ => (false, Some("This approval is decided.".to_owned())),
        };
        Ok(Self {
            id: ApprovalId::from_uuid(row.id),
            issue_id: IssueId::from_uuid(row.issue_id),
            run_id: row.run_id.map(RunId::from_uuid),
            requested_by_team_id: TeamId::from_uuid(row.requested_by_team_id),
            requested_by_agent: row.requested_by_agent,
            gate: row
                .gate
                .as_deref()
                .map(str::parse)
                .transpose()
                .map_err(internal)?,
            operation: row.operation,
            arguments: row.arguments,
            arguments_hash: row.arguments_hash,
            summary: row.summary,
            state,
            expires_at: row.expires_at.into(),
            decidable_by_member_id: MemberId::from_uuid(
                row.approver_member_id.unwrap_or(row.responsible_member_id),
            ),
            can_decide,
            cannot_decide_reason,
            decided_by_member_id: row.decided_by_member_id.map(MemberId::from_uuid),
            decided_at: row.decided_at.map(Into::into),
            note: row.note,
            result: row.result,
            base: row.base,
            created_at: row.created_at.into(),
        })
    }
}

/// An approval as the change feed shows it to everyone.
pub(crate) fn approval_change(row: ApprovalRow, kind: ChangeKind) -> Result<Change> {
    let approval = Approval::from_row(row, None)?;
    Change::new(
        "approval",
        approval.id.uuid(),
        kind,
        format!("approval of {}", approval.operation),
        &approval,
        Audience::issue(approval.issue_id),
    )
}

fn wait_note(prompt: &str) -> String {
    let line = prompt.lines().next().unwrap_or_default().trim();
    line.chars().take(200).collect()
}

/// Stores an ask on the run's issue with the wait it holds.
pub(super) async fn ask(
    cx: &mut Cx,
    kind: AskKind,
    prompt: &str,
    options: Vec<AskOption>,
    secret_name: Option<&str>,
    command: Option<&str>,
    wait: Option<String>,
) -> Result<Ask> {
    let caller = caller(cx)?;
    let prompt = required("prompt", prompt, PROMPT_MAX_CHARS)?;
    if options.len() > OPTIONS_MAX {
        return Err(Error::invalid_input(format!(
            "options: at most {OPTIONS_MAX}"
        )));
    }
    let mut checked: Vec<AskOption> = Vec::with_capacity(options.len());
    for option in options {
        let label = required("label", &option.label, LABEL_MAX_CHARS)?.to_owned();
        if checked.iter().any(|seen| seen.label == label) {
            return Err(Error::invalid_input(format!(
                "two options are labelled {label}"
            )));
        }
        let effect = required("effect", &option.effect, EFFECT_MAX_CHARS)?.to_owned();
        checked.push(AskOption { label, effect });
    }
    let command = command
        .map(|command| required("command", command, COMMAND_MAX_CHARS))
        .transpose()?;
    let id = AskId::new();
    let row = cx
        .tenant()
        .insert_ask(&NewAsk {
            id: id.uuid(),
            issue_id: caller.issue_id.uuid(),
            run_id: Some(caller.run_id.uuid()),
            team_id: caller.team_id.uuid(),
            kind: kind.as_str(),
            prompt,
            options: serde_json::to_value(&checked).map_err(internal)?,
            secret_name,
            command,
        })
        .await
        .map_err(internal)?;
    let note = wait.unwrap_or_else(|| wait_note(prompt));
    let wait = insert_wait(
        cx.tenant(),
        &WaitSpec {
            issue_id: caller.issue_id,
            kind: WaitKind::Ask,
            created_by_run_id: Some(caller.run_id),
            waited_issue_id: None,
            reference: Some(id.to_string()),
            note: (!note.is_empty()).then_some(note),
            due_at: None,
            max_age: None,
        },
    )
    .await?;
    let wait = Wait::from_row(wait)?;
    cx.changed(Change::new(
        "wait",
        wait.id.uuid(),
        ChangeKind::Created,
        "ask wait",
        &wait,
        Audience::issue(wait.issue_id),
    )?);
    notifications::ask_raised(&mut cx.tenant, &mut cx.changes, &row).await?;
    let ask = Ask::from_row(row, None)?;
    cx.changed(ask.change(ChangeKind::Created)?);
    Ok(ask)
}

/// A question for the issue's responsible member.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AskQuestionInput {
    /// The question, in Markdown, 1 to 4000 characters.
    pub prompt: String,
    /// Up to 10 answers to choose from, each saying what it will do. Leave out for a free
    /// answer.
    #[serde(default)]
    pub options: Vec<AskOption>,
    /// What the issue waits for, one line of at most 200 characters. Defaults to the
    /// question's first line.
    pub note: Option<String>,
}

pub struct AskQuestion;

impl Operation for AskQuestion {
    type Input = AskQuestionInput;
    type Output = Ask;

    const DEF: OperationDef = OperationDef {
        name: "ask.question",
        summary: "Ask a person a question",
        description: "Asks the issue's responsible member a question, with answers to choose \
            from that each say what they will do, or for a free answer, and returns the ask. \
            End your turn after asking: the run ends needing a person, the issue moves to Needs \
            you, and it wakes with the answer. Ask only what you cannot decide inside the work.",
        http: HttpBinding::post("/v1/toolset/ask_question"),
        capability: Capability::Issues,
        effect: Effect::Write,
        exposure: TEAMS,
        example: r#"{"prompt": "Which database should the service use?", "options": [{"label": "Postgres", "effect": "I set up Postgres and its migrations"}, {"label": "SQLite", "effect": "I keep a single file next to the binary"}]}"#,
    };

    async fn authorize(cx: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(team_only(cx))
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let note = note(input.note.as_deref())?;
        ask(
            cx,
            AskKind::Question,
            &input.prompt,
            input.options,
            None,
            None,
            note,
        )
        .await
    }
}

/// A secret to ask for.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AskSecretInput {
    /// What the secret is and why it is needed, in Markdown, 1 to 4000 characters.
    pub prompt: String,
    /// The environment variable name it is stored under, such as DEPLOY_TOKEN.
    pub name: String,
}

pub struct AskSecret;

impl Operation for AskSecret {
    type Input = AskSecretInput;
    type Output = Ask;

    const DEF: OperationDef = OperationDef {
        name: "ask.secret",
        summary: "Ask a person for a secret",
        description: "Asks the issue's responsible member for a secret and returns the ask. The \
            value is stored as a secret of this issue under the name given, and later runs on \
            the issue receive it as that environment variable; it is never shown to you, in the \
            transcript, or in any response. End your turn after asking: the issue wakes once \
            the secret is stored.",
        http: HttpBinding::post("/v1/toolset/ask_secret"),
        capability: Capability::Issues,
        effect: Effect::Write,
        exposure: TEAMS,
        example: r#"{"prompt": "The deploy needs a token for the staging cluster.", "name": "STAGING_TOKEN"}"#,
    };

    async fn authorize(cx: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(team_only(cx))
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let name = check_name(&input.name)?.to_owned();
        ask(
            cx,
            AskKind::Secret,
            &input.prompt,
            Vec::new(),
            Some(&name),
            None,
            Some(format!("The secret {name}")),
        )
        .await
    }
}

/// A step for a person to do by hand.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AskManualStepInput {
    /// What to do, in Markdown, 1 to 4000 characters.
    pub prompt: String,
    /// A command to run, shown ready to copy.
    pub command: Option<String>,
}

pub struct AskManualStep;

impl Operation for AskManualStep {
    type Input = AskManualStepInput;
    type Output = Ask;

    const DEF: OperationDef = OperationDef {
        name: "ask.manual_step",
        summary: "Ask a person to do a step by hand",
        description: "Asks the issue's responsible member to do a step only a person can do, \
            such as signing in or pressing a button elsewhere, with an optional command to run, \
            and returns the ask. End your turn after asking: the issue wakes when they mark it \
            done.",
        http: HttpBinding::post("/v1/toolset/ask_manual_step"),
        capability: Capability::Issues,
        effect: Effect::Write,
        exposure: TEAMS,
        example: r#"{"prompt": "Sign the worker in to the registry.", "command": "docker login registry.example.com"}"#,
    };

    async fn authorize(cx: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(team_only(cx))
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        ask(
            cx,
            AskKind::ManualStep,
            &input.prompt,
            Vec::new(),
            None,
            input.command.as_deref(),
            None,
        )
        .await
    }
}

/// A call to store for a person's approval.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AskApprovalInput {
    /// What the call does and why, in a sentence of at most 1000 characters.
    pub summary: String,
    /// The tool to call once approved, such as team_create.
    pub tool: String,
    /// Its exact input, which runs unchanged.
    pub input: Value,
}

/// A call stored for approval instead of run.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ApprovalRequired {
    /// Always approval_required.
    pub status: String,
    /// The stored call's approval.
    pub approval_id: ApprovalId,
    /// The approval.
    pub approval: Approval,
    /// What to do now.
    pub next: String,
}

pub struct AskApproval;

impl Operation for AskApproval {
    type Input = AskApprovalInput;
    type Output = ApprovalRequired;

    const DEF: OperationDef = OperationDef {
        name: "ask.approval",
        summary: "Ask a person to approve a call",
        description: "Stores a call to another tool for the issue's responsible member to \
            approve, and returns the approval. Approved, the call runs once, exactly as given, \
            as this team; refused or expired, it never runs. A call under a gate that is on is \
            stored this way on its own. A team can never ask to raise its own permissions or \
            budget. End your turn after asking: the issue wakes with the decision and the call's \
            result.",
        http: HttpBinding::post("/v1/toolset/ask_approval"),
        capability: Capability::Issues,
        effect: Effect::Write,
        exposure: TEAMS,
        example: r#"{"summary": "Archive the old prototype project", "tool": "project_archive", "input": {"project_id": "prj_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"}}"#,
    };

    async fn authorize(cx: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(team_only(cx))
    }

    async fn execute(_: &mut Cx, _: Self::Input) -> Result<Self::Output> {
        Err(Error::internal(
            "ask.approval is stored by the registry, which checks the call it names",
        ))
    }
}

/// A new ask to put in place of a withdrawn one.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AskReplacement {
    /// What to ask for.
    pub kind: AskKind,
    /// The question, the secret's purpose, or the step, 1 to 4000 characters.
    pub prompt: String,
    /// For a question: up to 10 answers, each saying what it will do.
    #[serde(default)]
    pub options: Vec<AskOption>,
    /// For a secret: the name to store it under.
    pub name: Option<String>,
    /// For a manual step: a command to run.
    pub command: Option<String>,
}

/// The ask to withdraw.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AskWithdrawInput {
    /// An open ask of this run's issue.
    pub ask_id: AskId,
    /// An ask to put in its place.
    pub replacement: Option<AskReplacement>,
}

/// The withdrawn ask, and the one that replaced it.
#[derive(Debug, Serialize, JsonSchema)]
pub struct AskWithdrawn {
    /// The withdrawn ask.
    pub withdrawn: Ask,
    /// The ask put in its place.
    pub replacement: Option<Ask>,
}

pub struct AskWithdraw;

impl Operation for AskWithdraw {
    type Input = AskWithdrawInput;
    type Output = AskWithdrawn;

    const DEF: OperationDef = OperationDef {
        name: "ask.withdraw",
        summary: "Withdraw an ask",
        description: "Withdraws an open ask of this run's issue, when it is no longer needed or \
            should be asked differently, and returns it. Give a replacement to ask again in its \
            place; without one, the issue no longer waits for it.",
        http: HttpBinding::post("/v1/toolset/ask_withdraw"),
        capability: Capability::Issues,
        effect: Effect::Write,
        exposure: TEAMS,
        example: r#"{"ask_id": "ask_019ad6a0c3e47b2a9f1d5e8c4b7a6d30", "replacement": {"kind": "question", "prompt": "Postgres or SQLite?", "options": []}}"#,
    };

    async fn authorize(cx: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(team_only(cx))
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let caller = caller(cx)?;
        let row = cx
            .tenant()
            .lock_ask(input.ask_id.uuid())
            .await
            .map_err(internal)?
            .filter(|row| row.issue_id == caller.issue_id.uuid())
            .ok_or_else(|| Error::not_found("this issue has no ask with this id"))?;
        if row.state != AskState::Open.as_str() {
            return Err(Error::conflict(format!("this ask is {}", row.state)));
        }
        let replacement = match input.replacement {
            None => None,
            Some(next) => {
                let secret = match (next.kind, next.name.as_deref()) {
                    (AskKind::Secret, Some(name)) => Some(check_name(name)?.to_owned()),
                    (AskKind::Secret, None) => {
                        return Err(Error::invalid_input("a secret replacement needs its name"));
                    }
                    (_, Some(_)) => {
                        return Err(Error::invalid_input("only a secret replacement has a name"));
                    }
                    (_, None) => None,
                };
                if next.kind != AskKind::Question && !next.options.is_empty() {
                    return Err(Error::invalid_input("only a question has options"));
                }
                if next.kind != AskKind::ManualStep && next.command.is_some() {
                    return Err(Error::invalid_input("only a manual step has a command"));
                }
                Some(
                    ask(
                        cx,
                        next.kind,
                        &next.prompt,
                        next.options,
                        secret.as_deref(),
                        next.command.as_deref(),
                        None,
                    )
                    .await?,
                )
            }
        };
        cx.tenant()
            .close_ask(
                row.id,
                AskState::Withdrawn.as_str(),
                None,
                None,
                replacement.as_ref().map(|ask| ask.id.uuid()),
            )
            .await
            .map_err(internal)?;
        cx.resolve_notifications(&notifications::ask_reference(row.id))
            .await?;
        let reference = AskId::from_uuid(row.id).to_string();
        let waits = cx
            .tenant()
            .lock_open_waits_on(WaitKind::Ask.as_str(), None, Some(&reference))
            .await
            .map_err(internal)?;
        for wait in &waits {
            cancel_wait(cx.tenant(), wait).await?;
        }
        let row = cx
            .tenant()
            .get_ask(row.id)
            .await
            .map_err(internal)?
            .ok_or_else(|| internal("a withdrawn ask is gone"))?;
        let withdrawn = Ask::from_row(row, None)?;
        cx.changed(withdrawn.change(ChangeKind::Updated)?);
        Ok(AskWithdrawn {
            withdrawn,
            replacement,
        })
    }
}

/// Fails as not found unless the caller can see the issue.
async fn visible_issue(cx: &mut Cx, issue: Uuid) -> Result<()> {
    find_row(cx, &IssueId::from_uuid(issue).to_string())
        .await
        .map(drop)
}

/// Keeps the rows whose issue the caller can see.
async fn visible<T>(cx: &mut Cx, rows: Vec<T>, issue: impl Fn(&T) -> Uuid) -> Result<Vec<T>> {
    let mut seen: HashMap<Uuid, bool> = HashMap::new();
    let mut kept = Vec::with_capacity(rows.len());
    for row in rows {
        let id = issue(&row);
        let shown = match seen.get(&id) {
            Some(shown) => *shown,
            None => {
                let shown = match visible_issue(cx, id).await {
                    Ok(()) => true,
                    Err(error) if error.code == gremlet_core::ErrorCode::NotFound => false,
                    Err(error) => return Err(error),
                };
                seen.insert(id, shown);
                shown
            }
        };
        if shown {
            kept.push(row);
        }
    }
    Ok(kept)
}

/// Which issues' asks or approvals to list.
#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AskListInput {
    /// One issue: an id or a key. Leave out for every issue you can see.
    pub issue: Option<String>,
    /// Only asks in this state, such as open.
    pub state: Option<AskState>,
}

/// Asks, newest first.
#[derive(Debug, Serialize, JsonSchema)]
pub struct AskListing {
    /// The asks.
    pub items: Vec<Ask>,
}

pub struct AskList;

impl Operation for AskList {
    type Input = AskListInput;
    type Output = AskListing;

    const DEF: OperationDef = OperationDef {
        name: "ask.list",
        summary: "List asks",
        description: "Lists the asks of one issue, or of every issue you can see, newest first, \
            at most 200. Each says who may answer it, whether you may, and why not.",
        http: HttpBinding::get("/v1/asks"),
        capability: Capability::Issues,
        effect: Effect::Read,
        exposure: PEOPLE,
        example: r#"{"state": "open"}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let issue = match &input.issue {
            Some(reference) => Some(find_row(cx, reference).await?.id),
            None => None,
        };
        let rows = cx
            .tenant()
            .list_asks(GuardFilter {
                issue_id: issue,
                state: input.state.map(AskState::as_str),
            })
            .await
            .map_err(internal)?;
        let rows = visible(cx, rows, |row| row.issue_id).await?;
        let viewer = viewer(cx);
        Ok(AskListing {
            items: rows
                .into_iter()
                .map(|row| Ask::from_row(row, viewer))
                .collect::<Result<_>>()?,
        })
    }
}

/// The ask to read.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AskGetInput {
    /// The ask's identifier.
    pub id: AskId,
}

async fn load_ask(cx: &mut Cx, id: AskId, lock: bool) -> Result<AskRow> {
    let row = if lock {
        cx.tenant().lock_ask(id.uuid()).await
    } else {
        cx.tenant().get_ask(id.uuid()).await
    }
    .map_err(internal)?
    .ok_or_else(|| Error::not_found("no ask has this id"))?;
    visible_issue(cx, row.issue_id)
        .await
        .map_err(|_| Error::not_found("no ask has this id"))?;
    Ok(row)
}

pub struct AskGet;

impl Operation for AskGet {
    type Input = AskGetInput;
    type Output = Ask;

    const DEF: OperationDef = OperationDef {
        name: "ask.get",
        summary: "Read an ask",
        description: "Returns one ask: what the team asked, the answers it offers and what each \
            will do, who may answer, and the answer once given. A secret's value is never in it.",
        http: HttpBinding::get("/v1/asks/{id}"),
        capability: Capability::Issues,
        effect: Effect::Read,
        exposure: PEOPLE,
        example: r#"{"id": "ask_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let row = load_ask(cx, input.id, false).await?;
        Ask::from_row(row, viewer(cx))
    }
}

/// The answer to an ask: give what its kind takes.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AskAnswerInput {
    /// The ask's identifier.
    pub id: AskId,
    /// For a question with options: the label of the answer chosen.
    pub choice: Option<String>,
    /// For a question: a free answer, or words to go with the choice. For a manual step: what
    /// was done. At most 4000 characters.
    pub text: Option<String>,
    /// For a secret: its value. It is stored as a secret of the issue and never returned.
    pub secret: Option<SecretValueInput>,
    /// For a manual step: true once it is done.
    pub done: Option<bool>,
}

pub struct AskAnswer;

impl Operation for AskAnswer {
    type Input = AskAnswerInput;
    type Output = Ask;

    const DEF: OperationDef = OperationDef {
        name: "ask.answer",
        summary: "Answer an ask",
        description: "Answers an open ask and wakes its issue with the answer: a choice or a \
            free answer to a question, the value of a secret, or done for a manual step. Only \
            the issue's responsible member answers; an owner or admin takes the issue over with \
            issue.update first. A secret is stored as a secret of the issue and never returned.",
        http: HttpBinding::post("/v1/asks/{id}/answer"),
        capability: Capability::Issues,
        effect: Effect::Write,
        exposure: PERSON_ONLY,
        example: r#"{"id": "ask_019ad6a0c3e47b2a9f1d5e8c4b7a6d30", "choice": "Postgres"}"#,
    };

    async fn authorize(cx: &mut Cx, input: &Self::Input) -> Result<Decision> {
        if cx.principal().team().is_some() {
            return Ok(Decision::Deny("only a person answers an ask".to_owned()));
        }
        let Some(row) = cx
            .tenant()
            .get_ask(input.id.uuid())
            .await
            .map_err(internal)?
        else {
            return Ok(Decision::Allow);
        };
        Ok(
            match may_act(viewer(cx), row.responsible_member_id, "answers its asks") {
                (true, _) => Decision::Allow,
                (false, reason) => Decision::Deny(reason.unwrap_or_default()),
            },
        )
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let row = load_ask(cx, input.id, true).await?;
        if row.state != AskState::Open.as_str() {
            return Err(Error::conflict(format!("this ask is {}", row.state)));
        }
        let kind: AskKind = row.kind.parse().map_err(internal)?;
        let text = optional("text", input.text.as_deref(), TEXT_MAX_CHARS)?;
        let text = (!text.is_empty()).then(|| text.to_owned());
        let mismatch = |what: &str| {
            Err(Error::invalid_input(format!(
                "a {kind} is not answered with {what}"
            )))
        };
        if kind != AskKind::Secret && input.secret.is_some() {
            return mismatch("a secret");
        }
        if kind != AskKind::ManualStep && input.done.is_some() {
            return mismatch("done");
        }
        if kind != AskKind::Question && input.choice.is_some() {
            return mismatch("a choice");
        }
        let answer = match kind {
            AskKind::Question => {
                let options: Vec<AskOption> =
                    serde_json::from_value(row.options.clone()).map_err(internal)?;
                if options.is_empty() {
                    let Some(text) = text else {
                        return Err(Error::invalid_input(
                            "this question takes a free answer: give text",
                        ));
                    };
                    json!({ "text": text })
                } else {
                    let choice = input.choice.as_deref().map(str::trim).unwrap_or_default();
                    let Some(option) = options.iter().find(|option| option.label == choice) else {
                        return Err(Error::invalid_input(format!(
                            "choice is one of: {}",
                            options
                                .iter()
                                .map(|option| option.label.as_str())
                                .collect::<Vec<_>>()
                                .join(", ")
                        )));
                    };
                    json!({ "choice": option.label, "effect": option.effect, "text": text })
                }
            }
            AskKind::Secret => {
                let (Some(secret), Some(name)) = (&input.secret, row.secret_name.as_deref()) else {
                    return Err(Error::invalid_input("this ask takes the secret's value"));
                };
                store(cx, SecretScope::Issue(row.issue_id), name, &secret.0).await?;
                json!({ "secret_name": name, "stored": true })
            }
            AskKind::ManualStep => {
                if input.done != Some(true) {
                    return Err(Error::invalid_input("mark the step done with done: true"));
                }
                json!({ "done": true, "text": text })
            }
        };
        let member = cx.principal().member_id();
        if !cx
            .tenant()
            .close_ask(
                row.id,
                AskState::Answered.as_str(),
                Some(&answer),
                Some(member.uuid()),
                None,
            )
            .await
            .map_err(internal)?
        {
            return Err(Error::conflict("this ask was closed meanwhile"));
        }
        cx.resolve_notifications(&notifications::ask_reference(row.id))
            .await?;
        let id = AskId::from_uuid(row.id);
        resolve_waits_on(
            cx.tenant(),
            WaitKind::Ask,
            None,
            Some(&id.to_string()),
            json!({ "ask_id": id, "kind": kind, "answer": answer }),
        )
        .await?;
        let row = load_ask(cx, id, false).await?;
        let ask = Ask::from_row(row, viewer(cx))?;
        cx.changed(ask.change(ChangeKind::Updated)?);
        Ok(ask)
    }
}

/// Which approvals to list.
#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ApprovalListInput {
    /// One issue: an id or a key. Leave out for every issue you can see.
    pub issue: Option<String>,
    /// Only approvals in this state, such as pending.
    pub state: Option<ApprovalState>,
    /// Only approvals requested by this team.
    pub team_id: Option<TeamId>,
    /// Exact handle of the agent that requested the approval.
    pub requester: Option<String>,
    /// Page size, 1 to 200 (default 50).
    #[schemars(range(min = 1, max = 200))]
    pub limit: Option<u32>,
    /// The cursor returned with the previous page, using the same filters.
    pub cursor: Option<String>,
}

/// A page of approvals, pending first and newest within each group.
/// The listing is live: an approval can move between groups and reappear after a decision.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ApprovalListing {
    /// The approvals.
    pub items: Vec<Approval>,
    /// Pass as `cursor` to get the next page. Null on the last page.
    pub next_cursor: Option<String>,
}

fn approval_cursor(cursor: &str) -> Result<(bool, OffsetDateTime, Uuid)> {
    let key = decode_cursor::<String>(cursor)?;
    let parse = || {
        let (pending, rest) = key.split_once(':')?;
        let pending = match pending {
            "1" => true,
            "0" => false,
            _ => return None,
        };
        let (nanos, id) = rest.split_once(':')?;
        let time = OffsetDateTime::from_unix_timestamp_nanos(nanos.parse().ok()?).ok()?;
        Some((pending, time, id.parse::<ApprovalId>().ok()?.uuid()))
    };
    parse().ok_or_else(|| Error::invalid_input("cursor is not one this API returned"))
}

pub struct ApprovalList;

impl Operation for ApprovalList {
    type Input = ApprovalListInput;
    type Output = ApprovalListing;

    const DEF: OperationDef = OperationDef {
        name: "approval.list",
        summary: "List approvals",
        description: "Lists the approvals of one issue, or of every issue you can see, pending \
            first and newest within each group. Filter by state, requesting team, or requester \
            handle, and follow next_cursor to see more.",
        http: HttpBinding::get("/v1/approvals"),
        capability: Capability::Issues,
        effect: Effect::Read,
        exposure: PEOPLE,
        example: r#"{"state": "pending"}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let size = limit(input.limit)?;
        let before = input.cursor.as_deref().map(approval_cursor).transpose()?;
        let issue = match &input.issue {
            Some(reference) => Some(find_row(cx, reference).await?.id),
            None => None,
        };
        let see_private = sight(cx).all;
        let mut rows = cx
            .tenant()
            .list_approvals(
                ApprovalFilter {
                    issue_id: issue,
                    state: input.state.map(ApprovalState::as_str),
                    team_id: input.team_id.map(TeamId::uuid),
                    requester: input.requester.as_deref(),
                    see_private,
                },
                before,
                i64::from(size) + 1,
            )
            .await
            .map_err(internal)?;
        let next_cursor = if rows.len() > size as usize {
            rows.pop();
            rows.last().map(|row| {
                encode_cursor(format!(
                    "{}:{}:{}",
                    u8::from(row.state == "pending"),
                    row.created_at.unix_timestamp_nanos(),
                    ApprovalId::from_uuid(row.id),
                ))
            })
        } else {
            None
        };
        let viewer = viewer(cx);
        Ok(ApprovalListing {
            next_cursor,
            items: rows
                .into_iter()
                .map(|row| Approval::from_row(row, viewer))
                .collect::<Result<_>>()?,
        })
    }
}

/// The approval to read.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ApprovalGetInput {
    /// The approval's identifier.
    pub id: ApprovalId,
}

async fn load_approval(cx: &mut Cx, id: ApprovalId, lock: bool) -> Result<ApprovalRow> {
    let row = if lock {
        cx.tenant().lock_approval(id.uuid()).await
    } else {
        cx.tenant().get_approval(id.uuid()).await
    }
    .map_err(internal)?
    .ok_or_else(|| Error::not_found("no approval has this id"))?;
    visible_issue(cx, row.issue_id)
        .await
        .map_err(|_| Error::not_found("no approval has this id"))?;
    Ok(row)
}

pub struct ApprovalGet;

impl Operation for ApprovalGet {
    type Input = ApprovalGetInput;
    type Output = Approval;

    const DEF: OperationDef = OperationDef {
        name: "approval.get",
        summary: "Read an approval",
        description: "Returns one approval: the stored call with its exact arguments and their \
            hash, the gate that stopped it, who may decide, the decision, and what the call \
            returned once it ran.",
        http: HttpBinding::get("/v1/approvals/{id}"),
        capability: Capability::Issues,
        effect: Effect::Read,
        exposure: PEOPLE,
        example: r#"{"id": "apr_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let row = load_approval(cx, input.id, false).await?;
        Approval::from_row(row, viewer(cx))
    }
}

/// A decision on an approval.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalDecision {
    /// Run the stored call once, unchanged.
    Approve,
    /// Never run it.
    Reject,
}

/// The decision.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ApprovalDecideInput {
    /// The approval's identifier.
    pub id: ApprovalId,
    /// approve or reject.
    pub decision: ApprovalDecision,
    /// What to tell the team, at most 2000 characters.
    pub note: Option<String>,
}

pub struct ApprovalDecide;

impl Operation for ApprovalDecide {
    type Input = ApprovalDecideInput;
    type Output = Approval;

    const DEF: OperationDef = OperationDef {
        name: "approval.decide",
        summary: "Approve or reject a stored call",
        description: "Decides a pending approval. Approved, the stored call runs at once, \
            exactly as stored, as the team that made it, and the approval returns with what it \
            returned; a harness prompt is allowed once, the next time the team makes the same \
            call. Rejected, the call never runs. Either way the issue wakes with the decision; a \
            rejected hire also names the hire request and its child entry. Only the issue's \
            responsible member decides, or the hiring policy's approver when it names one; an \
            owner or admin takes the issue over with issue.update first.",
        http: HttpBinding::post("/v1/approvals/{id}/decide"),
        capability: Capability::Issues,
        effect: Effect::Write,
        exposure: PERSON_ONLY,
        example: r#"{"id": "apr_019ad6a0c3e47b2a9f1d5e8c4b7a6d30", "decision": "approve"}"#,
    };

    async fn authorize(cx: &mut Cx, input: &Self::Input) -> Result<Decision> {
        if cx.principal().team().is_some() {
            return Ok(Decision::Deny(
                "only a person decides an approval".to_owned(),
            ));
        }
        let Some(row) = cx
            .tenant()
            .get_approval(input.id.uuid())
            .await
            .map_err(internal)?
        else {
            return Ok(Decision::Allow);
        };
        Ok(match may_decide(viewer(cx), &row) {
            (true, _) => Decision::Allow,
            (false, reason) => Decision::Deny(reason.unwrap_or_default()),
        })
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let row = load_approval(cx, input.id, true).await?;
        if row.state != ApprovalState::Pending.as_str() {
            return Err(Error::conflict(format!("this approval is {}", row.state)));
        }
        if row.expires_at <= OffsetDateTime::now_utc() {
            return Err(Error::conflict(
                "this approval expired; the call will not run",
            ));
        }
        let note = optional("note", input.note.as_deref(), DECISION_NOTE_MAX_CHARS)?;
        let note = (!note.is_empty()).then_some(note);
        let state = match input.decision {
            ApprovalDecision::Approve => ApprovalState::Approved,
            ApprovalDecision::Reject => ApprovalState::Rejected,
        };
        let member = cx.principal().member_id();
        if !cx
            .tenant()
            .decide_approval(row.id, state.as_str(), member.uuid(), note)
            .await
            .map_err(internal)?
        {
            return Err(Error::conflict(
                "this approval was decided or expired meanwhile",
            ));
        }
        cx.resolve_notifications(&notifications::approval_reference(row.id))
            .await?;
        let harness = row.gate.as_deref() == Some(Gate::HarnessPermission.as_str());
        if state == ApprovalState::Rejected || harness {
            let id = ApprovalId::from_uuid(row.id);
            let mut detail = json!({ "approval_id": id, "state": state, "note": note });
            if let Some((hire, child_key)) = super::staffing::hire_of(cx, &row).await? {
                detail["hire_request_id"] = json!(hire);
                detail["child_key"] = json!(child_key);
            }
            resolve_waits_on(
                cx.tenant(),
                WaitKind::Approval,
                None,
                Some(&id.to_string()),
                detail,
            )
            .await?;
        }
        let row = load_approval(cx, input.id, false).await?;
        cx.changed(approval_change(row.clone(), ChangeKind::Updated)?);
        Approval::from_row(row, viewer(cx))
    }
}

/// One gate's setting at one scope.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct GatePolicy {
    /// Where it applies.
    pub scope: GateScope,
    /// The project or team it applies to. Null for the organization.
    pub scope_id: Option<String>,
    /// The gate.
    pub gate: Gate,
    /// on: the action waits for approval; off: it runs without asking.
    pub mode: GateMode,
    /// Who set it last.
    pub updated_by_member_id: Option<MemberId>,
    /// When.
    pub updated_at: Timestamp,
}

impl GatePolicy {
    fn from_row(row: GatePolicyRow) -> Result<Self> {
        Ok(Self {
            scope: row.scope.parse().map_err(internal)?,
            scope_id: row
                .project_id
                .map(|id| ProjectId::from_uuid(id).to_string())
                .or_else(|| row.team_id.map(|id| TeamId::from_uuid(id).to_string())),
            gate: row.gate.parse().map_err(internal)?,
            mode: row.mode.parse().map_err(internal)?,
            updated_by_member_id: row.updated_by_member_id.map(MemberId::from_uuid),
            updated_at: row.updated_at.into(),
        })
    }
}

/// A gate's mode where no setting applies.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct GateDefault {
    /// The gate.
    pub gate: Gate,
    /// Its mode without a setting.
    pub mode: GateMode,
}

/// Nothing to choose: every setting is listed.
#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GatePolicyListInput {}

/// The gate settings, and each gate's mode without one.
#[derive(Debug, Serialize, JsonSchema)]
pub struct GatePolicyListing {
    /// Every setting, by gate and scope.
    pub items: Vec<GatePolicy>,
    /// Each gate's mode where nothing sets it: every gate is on.
    pub defaults: Vec<GateDefault>,
}

pub struct GatePolicyList;

impl Operation for GatePolicyList {
    type Input = GatePolicyListInput;
    type Output = GatePolicyListing;

    const DEF: OperationDef = OperationDef {
        name: "gate_policy.list",
        summary: "List the approval gates",
        description: "Lists the gate settings of the organization, its projects, and its teams. \
            A team's own setting wins over its project's, which wins over the organization's; \
            a gate nothing sets is on. The merge gate is off only where a project's setting \
            turns it off and the team's own does not turn it back on. Gates apply to teams \
            only: a person is never gated.",
        http: HttpBinding::get("/v1/gate_policies"),
        capability: Capability::Teams,
        effect: Effect::Read,
        exposure: PEOPLE,
        example: "{}",
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, _: Self::Input) -> Result<Self::Output> {
        let rows = cx.tenant().list_gate_policies().await.map_err(internal)?;
        Ok(GatePolicyListing {
            items: rows
                .into_iter()
                .map(GatePolicy::from_row)
                .collect::<Result<_>>()?,
            defaults: Gate::ALL
                .iter()
                .map(|gate| GateDefault {
                    gate: *gate,
                    mode: GateMode::On,
                })
                .collect(),
        })
    }
}

/// A gate's setting at one scope.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GatePolicySetInput {
    /// organization, project, or team.
    pub scope: GateScope,
    /// The project (prj_…) or team (team_…). Leave out for the organization.
    pub scope_id: Option<String>,
    /// The gate.
    pub gate: Gate,
    /// on or off.
    pub mode: GateMode,
}

pub struct GatePolicySet;

impl Operation for GatePolicySet {
    type Input = GatePolicySetInput;
    type Output = GatePolicy;

    const DEF: OperationDef = OperationDef {
        name: "gate_policy.set",
        summary: "Turn an approval gate on or off",
        description: "Sets a gate on or off for the organization, a project, or a team, and \
            returns the setting. The most specific setting wins. context_change cannot be set: \
            a team's rule changes always wait for approval. The merge gate is turned off only \
            for a project: only a project's rule lets a merge go without a person, so off for \
            the organization or a team is refused. Owners and admins only; never a team.",
        http: HttpBinding::post("/v1/gate_policies/set"),
        capability: Capability::Teams,
        effect: Effect::Write,
        exposure: PERSON_ONLY,
        example: r#"{"scope": "team", "scope_id": "team_019ad6a0c3e47b2a9f1d5e8c4b7a6d30", "gate": "hire", "mode": "off"}"#,
    };

    async fn authorize(cx: &mut Cx, _: &Self::Input) -> Result<Decision> {
        if cx.principal().team().is_some() {
            return Ok(Decision::Deny("a team never sets its own gates".to_owned()));
        }
        Ok(managers_only(
            cx,
            Self::DEF.capability,
            "set approval gates",
        ))
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        if input.gate == Gate::ContextChange {
            return Err(Error::invalid_input(
                "the context_change gate cannot be turned off: a team's rule changes always \
                 wait for a person's approval (D49)",
            ));
        }
        if input.mode == GateMode::Off
            && crate::guardrails::off_only_a_project_sets(input.gate, input.scope.as_str())
        {
            return Err(Error::invalid_input(format!(
                "the merge gate is turned off only for a project: only a project's rule lets a \
                 merge go without a person (GOV-5), so it cannot be off for {}. Set it on the \
                 project instead",
                match input.scope {
                    GateScope::Team => "a team",
                    _ => "the organization",
                }
            )));
        }
        let sight = &sight(cx);
        let reference = input.scope_id.as_deref().map(str::trim);
        let (project, team) = match (input.scope, reference) {
            (GateScope::Organization, None) => (None, None),
            (GateScope::Organization, Some(_)) => {
                return Err(Error::invalid_input(
                    "the organization's setting has no scope_id",
                ));
            }
            (GateScope::Project, Some(id)) => {
                let id: ProjectId = id
                    .parse()
                    .map_err(|_| Error::invalid_input("scope_id is a project id (prj_…)"))?;
                cx.tenant()
                    .get_project(id.uuid(), sight)
                    .await
                    .map_err(internal)?
                    .ok_or_else(|| Error::not_found("no project has this id"))?;
                (Some(id.uuid()), None)
            }
            (GateScope::Team, Some(id)) => {
                let id: TeamId = id
                    .parse()
                    .map_err(|_| Error::invalid_input("scope_id is a team id (team_…)"))?;
                cx.tenant()
                    .get_team(id.uuid(), sight)
                    .await
                    .map_err(internal)?
                    .ok_or_else(|| Error::not_found("no team has this id"))?;
                (None, Some(id.uuid()))
            }
            (_, None) => {
                return Err(Error::invalid_input("give the project or team as scope_id"));
            }
        };
        let member = cx.principal().member_id();
        let row = cx
            .tenant()
            .set_gate_policy(&NewGatePolicy {
                id: Uuid::now_v7(),
                scope: input.scope.as_str(),
                project_id: project,
                team_id: team,
                gate: input.gate.as_str(),
                mode: input.mode.as_str(),
                member_id: member.uuid(),
            })
            .await
            .map_err(internal)?;
        let id = row.id;
        let policy = GatePolicy::from_row(row)?;
        cx.changed(Change::new(
            "gate_policy",
            id,
            ChangeKind::Updated,
            format!(
                "{} gate {} for the {}",
                policy.gate, policy.mode, policy.scope
            ),
            &policy,
            Audience::within(
                policy.scope.as_str(),
                policy.scope_id.as_deref().unwrap_or_default(),
            ),
        )?);
        Ok(policy)
    }
}
