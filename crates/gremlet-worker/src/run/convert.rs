//! Translations between the adapter contract (gremlet-harness) and the run frames of the worker
//! protocol (proto/gremlet/worker/v1/run.proto).

use gremlet_core::context::{AgentBundle, Bundle, LEAD};
use gremlet_harness::{
    AgentRef, CompactionSpec, ContextRestore, ContextSpec, Delta, DeltaKind, EndReason, EndReport,
    EventKind, LeadAgent, NativeFiles, RosterAgent, TeamSnapshot,
};
use gremlet_proto::v1;
use serde_json::Value;
use sha2::{Digest as _, Sha256};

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
/// The compiled bundle an assignment carries, checked against its hash (section 20.5).
pub(crate) fn context(context: &v1::ContextBundle) -> Result<Bundle, String> {
    let hash: [u8; 32] = Sha256::digest(&context.bundle_json).into();
    if hash.as_slice() != context.hash.as_slice() {
        return Err("the context bundle does not match its hash".to_owned());
    }
    serde_json::from_slice(&context.bundle_json)
        .map_err(|error| format!("the context bundle could not be read: {error}"))
}

/// Whether the repository's own instruction files reach the session (section 20.8): admitted
/// when the bundle admits them to the lead, hidden for the roster entries it does not admit them
/// to, and hidden for the whole session otherwise. Without a bundle, an older platform's run is
/// admitted as before.
///
/// After a compaction the lead receives its restore text again, named by the bundle's hash, and
/// the harness compacts at the team's threshold when the team set one (D69).
pub(crate) fn context_spec(assign: &v1::Assign, context: Option<&Bundle>) -> ContextSpec {
    let threshold_tokens = assign
        .team
        .as_ref()
        .map(|team| team.compaction_threshold_tokens)
        .filter(|tokens| *tokens > 0);
    let Some(bundle) = context else {
        return ContextSpec {
            compaction: CompactionSpec {
                threshold_tokens,
                restore: None,
            },
            ..ContextSpec::default()
        };
    };
    let compaction = CompactionSpec {
        threshold_tokens,
        restore: bundle.agent(LEAD).map(|lead| ContextRestore {
            hash: assign
                .context
                .iter()
                .flat_map(|context| &context.hash)
                .map(|byte| format!("{byte:02x}"))
                .collect(),
            text: lead.restore_text(),
        }),
    };
    if !bundle.agent(LEAD).is_some_and(|lead| lead.native_files) {
        return ContextSpec {
            native_files: NativeFiles::Hide,
            compaction,
            ..ContextSpec::default()
        };
    }
    ContextSpec {
        native_files: NativeFiles::Admit,
        hide_native_for: bundle
            .agents
            .iter()
            .filter(|agent| agent.handle != LEAD && !agent.native_files)
            .map(|agent| agent.handle.clone())
            .collect(),
        compaction,
        ..ContextSpec::default()
    }
}

/// The team as the adapter receives it. With a compiled bundle, each agent's instructions are
/// its delivered text (section 20.6); without one, an older platform's instruction layers.
pub(crate) fn team(team: &v1::TeamSnapshot, context: Option<&Bundle>) -> TeamSnapshot {
    let delivered = |handle: &str| context?.agent(handle).map(AgentBundle::delivered_text);
    let lead = team.lead.clone().unwrap_or_default();
    let lead_instructions = delivered(LEAD).unwrap_or_else(|| {
        team.instructions
            .iter()
            .map(|layer| layer.text.as_str())
            .chain([lead.instructions.as_str()])
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n")
    });
    TeamSnapshot {
        lead: LeadAgent {
            instructions: lead_instructions,
            model: lead.model,
            effort: Some(lead.effort).filter(|e| !e.is_empty()),
        },
        roster: team
            .roster
            .iter()
            .map(|agent| RosterAgent {
                handle: agent.handle.clone(),
                description: agent.description.clone(),
                instructions: delivered(&agent.handle)
                    .unwrap_or_else(|| agent.instructions.clone()),
                model: Some(agent.model.clone()).filter(|m| !m.is_empty()),
                effort: Some(agent.effort.clone()).filter(|e| !e.is_empty()),
                tools: Some(agent.tools.clone()).filter(|t| !t.is_empty()),
            })
            .collect(),
        disciplines: team.disciplines.clone(),
    }
}

/// The first input of a run: what a new session that replaces one the worker could not resume
/// starts from, when there is one; the lead's trigger rules that the issue's labels already
/// match; then the items the platform assembled from its triggers, in order.
pub(crate) fn input(
    seed: Option<&str>,
    input: Option<&v1::RunInput>,
    context: Option<&Bundle>,
) -> String {
    let opening = context
        .and_then(|bundle| bundle.agent(LEAD))
        .and_then(AgentBundle::opening_text);
    seed.map(str::to_owned)
        .into_iter()
        .chain(opening)
        .chain(
            input
                .into_iter()
                .flat_map(|input| &input.items)
                .map(|item| item.text.clone()),
        )
        .filter(|text| !text.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use gremlet_core::context::{AgentFacts, Candidate, Facts, compile};
    use gremlet_core::id::TeamId;
    use gremlet_core::model::{ContextKind, LoadMode, OwnerType, RuleSource};
    use gremlet_harness::{Event, UsageTotals};

    fn native_files_for(roles: Option<&[&str]>) -> Bundle {
        let native = Candidate {
            rule_id: None,
            kind: ContextKind::Rule,
            owner: OwnerType::Project,
            key: "native-instructions".to_owned(),
            source: RuleSource::NativeFile,
            version: 1,
            description: "The repository's own instruction files".to_owned(),
            selector: roles.map_or_else(
                || serde_json::json!({}),
                |r| serde_json::json!({ "roles": r }),
            ),
            load_mode: LoadMode::Always,
            enabled: true,
            body: String::new(),
            origin: None,
        };
        let agent = |handle: &str| AgentFacts {
            handle: handle.to_owned(),
            disciplines: Vec::new(),
        };
        let facts = Facts {
            team_id: TeamId::new(),
            labels: None,
            agents: vec![agent(LEAD), agent("scout"), agent("scribe")],
        };
        compile(&[native], &facts).bundle
    }

    #[test]
    fn native_files_follow_the_bundle() {
        let assign = v1::Assign::default();
        let context_spec = |bundle: Option<&Bundle>| context_spec(&assign, bundle);
        assert_eq!(context_spec(None), ContextSpec::default());
        let all = context_spec(Some(&native_files_for(None)));
        assert_eq!(all.native_files, NativeFiles::Admit);
        assert!(all.hide_native_for.is_empty());
        let some = context_spec(Some(&native_files_for(Some(&[LEAD, "scout"]))));
        assert_eq!(some.native_files, NativeFiles::Admit);
        assert_eq!(some.hide_native_for, ["scribe"]);
        let none = context_spec(Some(&native_files_for(Some(&["scout"]))));
        assert_eq!(none.native_files, NativeFiles::Hide);
        let lead = native_files_for(None);
        let text = lead.agent(LEAD).unwrap().delivered_text();
        assert!(
            !text.contains("native-instructions"),
            "the files are not text: {text}"
        );
    }

    /// D69 (US-20.5): the lead's restore text is named by the hash the assignment carried, and
    /// the team's threshold reaches the adapter; 0 keeps the harness's own.
    #[test]
    fn a_compaction_restores_the_bundle_and_keeps_the_teams_threshold() {
        let bundle = native_files_for(None);
        let mut assign = v1::Assign {
            team: Some(v1::TeamSnapshot {
                compaction_threshold_tokens: 120_000,
                ..Default::default()
            }),
            context: Some(v1::ContextBundle {
                hash: vec![0xab, 0x01],
                bundle_json: Vec::new(),
            }),
            ..Default::default()
        };
        let spec = context_spec(&assign, Some(&bundle));
        assert_eq!(spec.compaction.threshold_tokens, Some(120_000));
        let restore = spec.compaction.restore.unwrap();
        assert_eq!(restore.hash, "ab01");
        assert!(
            restore
                .text
                .starts_with(gremlet_core::context::COMPACTED_NOTICE),
            "{}",
            restore.text
        );
        assign.team = None;
        let spec = context_spec(&assign, None);
        assert_eq!(spec.compaction, CompactionSpec::default());
    }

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
