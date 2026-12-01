//! Translations between the adapter contract (gremlet-harness) and the run frames of the worker
//! protocol (proto/gremlet/worker/v1/run.proto).

use gremlet_harness::{
    AgentRef, Delta, DeltaKind, EndReason, EndReport, EventKind, LeadAgent, RosterAgent,
    TeamSnapshot,
};
use gremlet_proto::v1;
use serde_json::Value;

/// The agent id a frame carries for an [`AgentRef`]: `lead` for the session's main agent and
/// `subagent:<native reference>` for a subagent instance. The platform maps these to its
/// session_agent rows (section 3.5).
pub(crate) fn agent_id(agent: &AgentRef) -> String {
    match agent {
        AgentRef::Lead => "lead".to_owned(),
        AgentRef::Subagent { native_ref, .. } => format!("subagent:{native_ref}"),
    }
}

/// The kind string and JSON payload of an event, as section 11.1 names them.
pub(crate) fn kind_and_payload(kind: &EventKind) -> (String, Value) {
    let value = serde_json::to_value(kind).unwrap_or(Value::Null);
    let name = value
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or("raw")
        .to_owned();
    let payload = value.get("payload").cloned().unwrap_or(Value::Null);
    (name, payload)
}

pub(crate) fn delta(delta: &Delta) -> v1::Delta {
    v1::Delta {
        agent_id: agent_id(&delta.agent),
        item_id: delta.item_id.clone().unwrap_or_default(),
        kind: match delta.kind {
            DeltaKind::Text => "message",
            DeltaKind::Reasoning => "reasoning",
        }
        .to_owned(),
        text: delta.text.clone(),
    }
}

pub(crate) fn end_report(report: &EndReport) -> v1::EndReport {
    let mut out = v1::EndReport {
        harness_session_id: report.harness_session_id.clone(),
        usage_json: serde_json::to_vec(&report.usage).unwrap_or_default(),
        ..Default::default()
    };
    match &report.reason {
        EndReason::Completed => out.reason = "completed".into(),
        EndReason::Interrupted => out.reason = "interrupted".into(),
        EndReason::Limit { resets_at } => {
            out.reason = "limit".into();
            out.resets_at = resets_at.as_deref().and_then(parse_time);
        }
        EndReason::AuthRequired => out.reason = "auth_required".into(),
        EndReason::ContextOverflow => out.reason = "context_overflow".into(),
        EndReason::HarnessError {
            code,
            message,
            retryable,
        } => {
            out.reason = "harness_error".into();
            out.error_code.clone_from(code);
            out.error_message.clone_from(message);
            out.retryable = *retryable;
        }
    }
    out
}

/// An end report for an attempt that ended in the worker rather than in the harness.
pub(crate) fn worker_error(code: &str, message: &str, retryable: bool) -> v1::EndReport {
    v1::EndReport {
        reason: "harness_error".into(),
        error_code: code.into(),
        error_message: message.into(),
        retryable,
        ..Default::default()
    }
}

fn parse_time(text: &str) -> Option<prost_types::Timestamp> {
    let at =
        time::OffsetDateTime::parse(text, &time::format_description::well_known::Rfc3339).ok()?;
    let nanos = at.unix_timestamp_nanos();
    Some(prost_types::Timestamp {
        seconds: i64::try_from(nanos.div_euclid(1_000_000_000)).ok()?,
        nanos: i32::try_from(nanos.rem_euclid(1_000_000_000)).ok()?,
    })
}

/// The team as the adapter contract describes it. The instruction layers come first in the
/// lead's appended text, in the order the platform sent them (AGT-7).
pub(crate) fn team(team: &v1::TeamSnapshot) -> TeamSnapshot {
    let lead = team.lead.clone().unwrap_or_default();
    let mut instructions: Vec<&str> = team
        .instructions
        .iter()
        .map(|layer| layer.text.as_str())
        .filter(|text| !text.is_empty())
        .collect();
    if !lead.instructions.is_empty() {
        instructions.push(&lead.instructions);
    }
    TeamSnapshot {
        lead: LeadAgent {
            instructions: instructions.join("\n\n"),
            model: lead.model,
            effort: Some(lead.effort).filter(|e| !e.is_empty()),
        },
        roster: team
            .roster
            .iter()
            .map(|agent| RosterAgent {
                handle: agent.handle.clone(),
                description: agent.description.clone(),
                instructions: agent.instructions.clone(),
                model: Some(agent.model.clone()).filter(|m| !m.is_empty()),
                effort: Some(agent.effort.clone()).filter(|e| !e.is_empty()),
                tools: Some(agent.tools.clone()).filter(|t| !t.is_empty()),
            })
            .collect(),
    }
}

/// The first input of a run: the items the platform assembled from its triggers, in order.
pub(crate) fn input(input: Option<&v1::RunInput>) -> String {
    input
        .map(|input| {
            input
                .items
                .iter()
                .map(|item| item.text.as_str())
                .filter(|text| !text.is_empty())
                .collect::<Vec<_>>()
                .join("\n\n")
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use gremlet_harness::{Event, UsageTotals};

    #[test]
    fn events_keep_their_kind_and_payload() {
        let message = Event {
            agent: AgentRef::Subagent {
                native_ref: "a1".into(),
                handle: Some("reviewer".into()),
            },
            item_id: Some("m1".into()),
            backfilled: true,
            kind: EventKind::Message {
                text: "done".into(),
                is_final: true,
            },
        };
        let (kind, payload) = kind_and_payload(&message.kind);
        assert_eq!(kind, "message");
        assert_eq!(payload, serde_json::json!({"text": "done", "final": true}));
        assert_eq!(agent_id(&message.agent), "subagent:a1");
        assert_eq!(agent_id(&AgentRef::Lead), "lead");
        let (kind, _) = kind_and_payload(&EventKind::SteerAccepted { text: "x".into() });
        assert_eq!(kind, "steer.accepted");
    }

    #[test]
    fn end_reports_name_their_reason() {
        let report = EndReport {
            reason: EndReason::Limit {
                resets_at: Some("2026-12-01T10:00:00Z".into()),
            },
            harness_session_id: "s".into(),
            usage: UsageTotals::default(),
        };
        let out = end_report(&report);
        assert_eq!(out.reason, "limit");
        assert_eq!(out.resets_at.map(|t| t.seconds), Some(1_796_119_200));
        let error = end_report(&EndReport {
            reason: EndReason::HarnessError {
                code: "process_exited".into(),
                message: "gone".into(),
                retryable: true,
            },
            harness_session_id: String::new(),
            usage: UsageTotals::default(),
        });
        assert_eq!(
            (
                error.reason.as_str(),
                error.error_code.as_str(),
                error.retryable
            ),
            ("harness_error", "process_exited", true)
        );
    }
}
