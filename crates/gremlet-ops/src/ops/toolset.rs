//! The operations only a team's run calls (architecture sections 5.4, 5.8, and 9.3): timers and
//! waits on background commands, cancelling a wait, and the run report that declares the run's
//! outcome with a one-line note (RUN-8, RUN-9). A wait on another team's issue needs no call:
//! a team that creates an issue for another team waits on it (section 5.8).

use gremlet_core::id::WaitId;
use gremlet_core::model::{WaitKind, WaitResolution};
use gremlet_core::principal::TeamCaller;
use gremlet_core::{Error, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use time::{Duration, OffsetDateTime};

use super::orchestration::{Run, Wait};
use super::structure::optional;
use crate::operation::{
    Capability, Change, ChangeKind, Cx, Decision, Effect, Exposure, HttpBinding, Operation,
    OperationDef,
};
use crate::orchestration::{WAIT_MAX_AGE, WaitSpec, cancel_wait, insert_wait, run_change};
use crate::platform::internal;

/// Served only to the agents of a run, through the injected toolset.
const TEAMS: Exposure = Exposure {
    api: false,
    mcp_remote: false,
    mcp_injected: true,
    cli: false,
};

const NOTE_MAX_CHARS: usize = 200;

/// The furthest ahead a timer may come due: a wait lives at most 28 days.
const TIMER_MAX: Duration = Duration::days(27);

pub(super) fn team_only(cx: &Cx) -> Decision {
    if cx.principal().team().is_some() {
        Decision::Allow
    } else {
        Decision::Deny("only an agent of a team's run calls this tool".to_owned())
    }
}

pub(super) fn caller(cx: &Cx) -> Result<TeamCaller> {
    cx.principal()
        .team()
        .cloned()
        .ok_or_else(|| Error::forbidden("only an agent of a team's run calls this tool"))
}

pub(super) fn note(value: Option<&str>) -> Result<Option<String>> {
    let text = optional("note", value, NOTE_MAX_CHARS)?;
    if text.contains('\n') {
        return Err(Error::invalid_input("note is one line"));
    }
    Ok((!text.is_empty()).then(|| text.to_owned()))
}

async fn register(cx: &mut Cx, spec: WaitSpec) -> Result<Wait> {
    let row = insert_wait(cx.tenant(), &spec).await?;
    let wait = Wait::from_row(row)?;
    cx.changed(
        Change::new(
            "wait",
            wait.id.uuid(),
            ChangeKind::Created,
            format!("{} wait", wait.kind),
            &wait,
        )?
        .on_issue(wait.issue_id),
    );
    Ok(wait)
}

/// When the timer comes due.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WaitTimerInput {
    /// Seconds from now, 1 to 2332800 (27 days). Not with at.
    pub after_seconds: Option<u64>,
    /// The moment, as RFC 3339, at most 27 days ahead. Not with after_seconds.
    pub at: Option<String>,
    /// What the issue waits for, one line of at most 200 characters, shown on the issue and
    /// given back when the timer fires.
    pub note: Option<String>,
}

pub struct WaitTimer;

impl Operation for WaitTimer {
    type Input = WaitTimerInput;
    type Output = Wait;

    const DEF: OperationDef = OperationDef {
        name: "wait.timer",
        summary: "Wake this issue later",
        description: "Registers a timer on the issue of this run and returns the wait. End the \
            turn after it: the run ends as waiting, the team takes other work, and the issue \
            wakes with a timer trigger when the timer comes due. Give after_seconds or at.",
        http: HttpBinding::post("/v1/toolset/wait_timer"),
        capability: Capability::Issues,
        effect: Effect::Write,
        exposure: TEAMS,
        example: r#"{"after_seconds": 3600, "note": "Check the deploy again"}"#,
    };

    async fn authorize(cx: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(team_only(cx))
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let caller = caller(cx)?;
        let now = OffsetDateTime::now_utc();
        let due = match (input.after_seconds, input.at.as_deref()) {
            (Some(seconds), None) => {
                let seconds = i64::try_from(seconds).unwrap_or(i64::MAX);
                if seconds < 1 || seconds > TIMER_MAX.whole_seconds() {
                    return Err(Error::invalid_input(
                        "after_seconds is between 1 and 2332800 (27 days)",
                    ));
                }
                now + Duration::seconds(seconds)
            }
            (None, Some(at)) => {
                let at = OffsetDateTime::parse(at, &time::format_description::well_known::Rfc3339)
                    .map_err(|_| {
                        Error::invalid_input("at is an RFC 3339 time, such as 2027-01-15T09:00:00Z")
                    })?;
                if at <= now || at > now + TIMER_MAX {
                    return Err(Error::invalid_input(
                        "at is in the future and at most 27 days ahead",
                    ));
                }
                at
            }
            _ => {
                return Err(Error::invalid_input(
                    "give after_seconds or at, and only one of them",
                ));
            }
        };
        register(
            cx,
            WaitSpec {
                issue_id: caller.issue_id,
                kind: WaitKind::Timer,
                created_by_run_id: Some(caller.run_id),
                waited_issue_id: None,
                reference: None,
                note: note(input.note.as_deref())?,
                due_at: Some(due),
                max_age: Some((due - now + Duration::DAY).min(WAIT_MAX_AGE * 4)),
            },
        )
        .await
    }
}

/// The background command to wait for.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WaitCommandInput {
    /// The id command_start_background returned, such as cmd_0190….
    pub command_id: String,
    /// What the issue waits for, one line of at most 200 characters.
    pub note: Option<String>,
}

pub struct WaitCommand;

impl Operation for WaitCommand {
    type Input = WaitCommandInput;
    type Output = Wait;

    const DEF: OperationDef = OperationDef {
        name: "wait.command",
        summary: "Wake this issue when a background command exits",
        description: "Registers a wait on a background command started with \
            command_start_background and returns it. End the turn after it: the run ends as \
            waiting, and the issue wakes with the command's exit code and last output when it \
            exits, is stopped, or is lost with its worker.",
        http: HttpBinding::post("/v1/toolset/wait_command"),
        capability: Capability::Issues,
        effect: Effect::Write,
        exposure: TEAMS,
        example: r#"{"command_id": "cmd_019ad6a0c3e47b2a9f1d5e8c4b7a6d30", "note": "The integration tests"}"#,
    };

    async fn authorize(cx: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(team_only(cx))
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let caller = caller(cx)?;
        let command = input.command_id.trim();
        if !(1..=200).contains(&command.len()) {
            return Err(Error::invalid_input("command_id is 1 to 200 characters"));
        }
        register(
            cx,
            WaitSpec {
                issue_id: caller.issue_id,
                kind: WaitKind::Command,
                created_by_run_id: Some(caller.run_id),
                waited_issue_id: None,
                reference: Some(command.to_owned()),
                note: note(input.note.as_deref())?,
                due_at: None,
                max_age: None,
            },
        )
        .await
    }
}

/// The wait to cancel.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WaitCancelInput {
    /// An open wait of this run's issue.
    pub wait_id: WaitId,
}

pub struct WaitCancel;

impl Operation for WaitCancel {
    type Input = WaitCancelInput;
    type Output = Wait;

    const DEF: OperationDef = OperationDef {
        name: "wait.cancel",
        summary: "Cancel a wait of this issue",
        description: "Cancels an open wait of this run's issue, without waking it, and returns \
            the wait. Waits are listed with wait_list.",
        http: HttpBinding::post("/v1/toolset/wait_cancel"),
        capability: Capability::Issues,
        effect: Effect::Write,
        exposure: TEAMS,
        example: r#"{"wait_id": "wait_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"}"#,
    };

    async fn authorize(cx: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(team_only(cx))
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let caller = caller(cx)?;
        let issue = caller.issue_id.uuid();
        let open = cx
            .tenant()
            .list_waits(issue, false)
            .await
            .map_err(internal)?;
        let wait = open
            .into_iter()
            .find(|wait| wait.id == input.wait_id.uuid())
            .ok_or_else(|| Error::not_found("this issue has no open wait with this id"))?;
        cancel_wait(cx.tenant(), &wait).await?;
        let row = cx
            .tenant()
            .list_waits(issue, true)
            .await
            .map_err(internal)?
            .into_iter()
            .find(|row| row.id == wait.id)
            .ok_or_else(|| Error::internal("a cancelled wait is gone"))?;
        let wait = Wait::from_row(row)?;
        debug_assert_eq!(wait.resolution, Some(WaitResolution::Canceled));
        cx.changed(
            Change::new(
                "wait",
                wait.id.uuid(),
                ChangeKind::Updated,
                format!("{} wait", wait.kind),
                &wait,
            )?
            .on_issue(wait.issue_id),
        );
        Ok(wait)
    }
}

/// The outcome a lead declares for its run (RUN-8).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ReportedOutcome {
    /// The work asked for is done, or nothing further is needed now; no wait may be open.
    Finished,
    /// The issue waits for what this run registered: at least one wait must be open.
    Waiting,
    /// A person must act before the team can go on; say what in the note.
    NeedsYou,
    /// The team cannot do this work; say why in the note. The issue becomes blocked.
    Failed,
}

impl ReportedOutcome {
    fn as_str(self) -> &'static str {
        match self {
            Self::Finished => "finished",
            Self::Waiting => "waiting",
            Self::NeedsYou => "needs_you",
            Self::Failed => "failed",
        }
    }
}

/// The run's outcome and its note.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RunReportInput {
    /// The outcome of this run.
    pub outcome: ReportedOutcome,
    /// One line of at most 200 characters, shown on the issue and the team instead of a comment
    /// when nothing else needs saying.
    pub note: Option<String>,
}

/// The run as reported, and what the agent does next.
#[derive(Debug, Serialize, JsonSchema)]
pub struct RunReported {
    /// The run.
    pub run: Run,
    /// What happens now.
    pub next: String,
}

pub struct ReportRun;

impl Operation for ReportRun {
    type Input = RunReportInput;
    type Output = RunReported;

    const DEF: OperationDef = OperationDef {
        name: "run.report",
        summary: "End this run with its outcome",
        description: "Declares the outcome of this run (finished, waiting, needs_you, or failed) \
            with an optional one-line note shown on the issue and the team, then end the turn: \
            the run ends when the turn does. waiting needs an open wait; finished needs none. \
            A stop, a harness failure, or an open ask decides the outcome before this report.",
        http: HttpBinding::post("/v1/toolset/run_report"),
        capability: Capability::Issues,
        effect: Effect::Write,
        exposure: TEAMS,
        example: r#"{"outcome": "finished", "note": "Filed three issues for the development team"}"#,
    };

    async fn authorize(cx: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(team_only(cx))
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let caller = caller(cx)?;
        let note = note(input.note.as_deref())?;
        let open = cx
            .tenant()
            .list_waits(caller.issue_id.uuid(), false)
            .await
            .map_err(internal)?
            .len();
        match input.outcome {
            ReportedOutcome::Waiting if open == 0 => {
                return Err(Error::conflict(
                    "nothing is open to wait for: register a wait with wait_timer or \
                     wait_command, or create an issue for another team, then report waiting",
                ));
            }
            ReportedOutcome::Finished if open > 0 => {
                return Err(Error::conflict(format!(
                    "this issue has {open} open waits: report waiting, or cancel them with \
                     wait_cancel first"
                )));
            }
            _ => {}
        }
        let run = caller.run_id.uuid();
        cx.tenant()
            .set_run_report(run, input.outcome.as_str(), note.as_deref())
            .await
            .map_err(internal)?;
        let row = cx
            .tenant()
            .get_run(run)
            .await
            .map_err(internal)?
            .ok_or_else(|| Error::internal("a run being reported is gone"))?;
        let change = run_change(cx.tenant(), &row, ChangeKind::Updated).await?;
        cx.changed(change);
        let sight = super::structure::sight(cx);
        let run = Run::load(cx.tenant(), row, &sight).await?;
        Ok(RunReported {
            run,
            next: "Recorded. End your turn now: the run ends with it, with this outcome and note."
                .to_owned(),
        })
    }
}
