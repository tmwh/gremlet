//! Run frames on a worker session (sections 4.4 to 4.6): reconciliation at Welcome, the
//! outbox of commands, and what workers report about their attempts. Every decision and every
//! write is the platform's ([`RunService`] and the orchestrator's reports); this module only
//! translates between frames and the platform.

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use serde_json::{Value, json};
use time::OffsetDateTime;
use uuid::Uuid;

use gremlet_core::blob::BlobHash;
use gremlet_core::worker::WorkerCredential;
use gremlet_ops::runs::{
    BatchOutcome, CancelReason, Command, DeliverMode, EndReport, GitCredentialAnswer,
    GitCredentialRequest, HeldAttempt, IncomingDelta, IncomingEvent, PermissionReport,
    ReconcileAction, Reconciliation, ReportedPhase, RepositorySpec, RunService, SignalReport,
    StatusReport, TOOLSET_VERSION, ToolCallReport,
};
use gremlet_ops::{AfterIssue, FetchShape, IgnoredFiles, Platform, WorkspaceMode};
use gremlet_proto::v1::{
    self, Ack, PlatformFrame, RunAck, RunReconcile, RunReconcileAction, platform_frame,
    worker_frame,
};

/// What a run frame asks of the session.
pub(crate) enum Reply {
    /// Nothing to send.
    None,
    /// Send this frame.
    Frame(platform_frame::Frame),
    /// Send this frame, then close: the worker sent something the session cannot go on from.
    Close(platform_frame::Frame, &'static str),
}

/// The run side of one connection.
pub(crate) struct RunSession {
    platform: Arc<Platform>,
    /// Commands sent on this connection and not yet acknowledged. A new connection sends
    /// every unacknowledged command again; the worker ignores ids it already applied.
    sent: HashSet<Uuid>,
}

impl RunSession {
    pub(crate) fn new(platform: Arc<Platform>) -> Self {
        Self {
            platform,
            sent: HashSet::new(),
        }
    }

    pub(crate) fn service(&self) -> &RunService {
        self.platform.runs()
    }

    /// The commands of the outbox this connection has not sent yet, as frames. Call
    /// [`RunSession::sent`] with their ids once they are on the socket.
    pub(crate) async fn pending(
        &mut self,
        worker: &WorkerCredential,
    ) -> gremlet_ops::Result<Vec<(Uuid, PlatformFrame)>> {
        let outbox = self.service().outbox(worker).await?;
        let waiting: HashSet<Uuid> = outbox.iter().map(|command| command.id).collect();
        self.sent.retain(|id| waiting.contains(id));
        Ok(outbox
            .into_iter()
            .filter(|command| !self.sent.contains(&command.id))
            .map(|command| {
                let frame = PlatformFrame {
                    command_id: command.id.to_string(),
                    frame: Some(encode(
                        command.command,
                        command.environment,
                        command
                            .account_key
                            .as_ref()
                            .map(|key| key.expose().to_owned()),
                    )),
                };
                (command.id, frame)
            })
            .collect())
    }

    pub(crate) async fn sent(
        &mut self,
        worker: &WorkerCredential,
        ids: &[Uuid],
    ) -> gremlet_ops::Result<()> {
        self.sent.extend(ids.iter().copied());
        self.service().delivered(worker, ids).await
    }

    /// Handle a run frame. An error leaves the frame unacknowledged, so the worker sends it
    /// again.
    pub(crate) async fn handle(
        &self,
        worker: &WorkerCredential,
        frame: worker_frame::Frame,
    ) -> gremlet_ops::Result<Reply> {
        let service = self.platform.runs();
        match frame {
            worker_frame::Frame::CommandAck(ack) => {
                service.acknowledged(worker, &ack.command_ids).await?;
            }
            worker_frame::Frame::EventBatch(batch) => {
                let events: Vec<_> = batch.events.into_iter().map(event).collect();
                let ack = |acked_seq| {
                    platform_frame::Frame::Ack(Ack {
                        runs: vec![RunAck {
                            run_id: batch.run_id.clone(),
                            attempt: batch.attempt,
                            acked_seq,
                            manifest_version: 0,
                        }],
                        signal_ids: Vec::new(),
                    })
                };
                return Ok(
                    match service
                        .store_events(worker, &batch.run_id, batch.attempt, &events)
                        .await?
                    {
                        BatchOutcome::Stored { acked_seq } => Reply::Frame(ack(acked_seq)),
                        BatchOutcome::Gap { acked_seq } => Reply::Close(
                            ack(acked_seq),
                            "an event batch skipped sequence numbers: send again from the acknowledged mark",
                        ),
                        BatchOutcome::Fenced | BatchOutcome::Unknown => Reply::None,
                    },
                );
            }
            worker_frame::Frame::DeltaBatch(batch) => {
                let deltas: Vec<_> = batch
                    .deltas
                    .into_iter()
                    .map(|delta| IncomingDelta {
                        agent: delta.agent_id,
                        item_id: delta.item_id,
                        kind: delta.kind,
                        text: delta.text,
                    })
                    .collect();
                service
                    .deltas(worker, &batch.run_id, batch.attempt, &deltas)
                    .await?;
            }
            worker_frame::Frame::RunStatus(status) => {
                if let Some(report) = status_report(status) {
                    self.platform.worker_status(worker, &report).await?;
                }
            }
            worker_frame::Frame::Signal(signal) => {
                let report = SignalReport {
                    occurred_at: time_of(signal.at),
                    payload: json_of(&signal.payload_json),
                    run_id: signal.run_id,
                    attempt: signal.attempt,
                    signal_id: signal.signal_id.clone(),
                    kind: signal.kind,
                };
                if self.platform.worker_signal(worker, &report).await? {
                    return Ok(Reply::Frame(platform_frame::Frame::Ack(Ack {
                        runs: Vec::new(),
                        signal_ids: vec![signal.signal_id],
                    })));
                }
            }
            worker_frame::Frame::ToolCall(call) => {
                let report = ToolCallReport {
                    arguments: json_of(&call.arguments_json),
                    run_id: call.run_id,
                    attempt: call.attempt,
                    call_id: call.call_id,
                    agent: call.agent_id,
                    tool: call.tool,
                };
                service.tool_call(worker, report).await?;
            }
            worker_frame::Frame::PermissionRequest(request) => {
                let report = PermissionReport {
                    input: json_of(&request.input_json),
                    run_id: request.run_id,
                    attempt: request.attempt,
                    request_id: request.request_id,
                    agent: request.agent_id,
                    tool: request.tool,
                };
                service.permission(worker, report).await?;
            }
            _ => {}
        }
        Ok(Reply::None)
    }
}

/// Answers git's credential request for an attempt's workspace (section 14.2) on the worker's
/// live connection, without holding up its other frames. The answer is never a command, so the
/// credential is not stored; a worker that is gone by then gets nothing, and git asks again.
pub(crate) fn git_credential(
    gateway: crate::Gateway,
    worker: WorkerCredential,
    request: v1::GitCredentialRequest,
) {
    tokio::spawn(async move {
        let answer = match gateway.runs() {
            None => GitCredentialAnswer::Refused("this gateway runs no runs".into()),
            Some(platform) => {
                let asked = GitCredentialRequest {
                    run_id: request.run_id,
                    attempt: request.attempt,
                    url: request.url,
                    read_only: request.read_only,
                };
                match platform.runs().git_credential(&worker, &asked).await {
                    Ok(answer) => answer,
                    Err(error) => {
                        tracing::error!(%error, worker_id = %worker.worker_id, "could not answer a git credential request");
                        GitCredentialAnswer::Refused(
                            "the platform could not mint a credential; try again".into(),
                        )
                    }
                }
            }
        };
        let frame = match answer {
            GitCredentialAnswer::Granted {
                username,
                password,
                expires_at,
            } => v1::GitCredential {
                request_id: request.request_id,
                username,
                password: password.expose().to_owned(),
                expires_at: Some(SystemTime::from(expires_at).into()),
                refused: String::new(),
            },
            GitCredentialAnswer::Refused(reason) => v1::GitCredential {
                request_id: request.request_id,
                refused: reason,
                ..Default::default()
            },
        };
        gateway.send_to_worker(
            worker.worker_id,
            platform_frame::Frame::GitCredential(frame),
        );
    });
}

/// The attempts a worker lists in Hello.
pub(crate) fn held(hello: &v1::Hello) -> Vec<HeldAttempt> {
    hello
        .runs
        .iter()
        .map(|run| HeldAttempt {
            run_id: run.run_id.clone(),
            attempt: run.attempt,
            last_seq: run.last_seq,
        })
        .collect()
}

/// The platform's answer to those attempts, for Welcome.
pub(crate) fn welcome_runs(reconciliation: Reconciliation) -> (Vec<RunReconcile>, Vec<String>) {
    let runs = reconciliation
        .runs
        .into_iter()
        .map(|run| {
            let (action, resume_from_seq) = match run.action {
                ReconcileAction::Continue { resume_from_seq } => {
                    (RunReconcileAction::Continue, resume_from_seq)
                }
                ReconcileAction::Fenced => (RunReconcileAction::Fenced, 0),
                ReconcileAction::Unknown => (RunReconcileAction::Unknown, 0),
            };
            RunReconcile {
                run_id: run.run_id,
                attempt: run.attempt,
                action: action.into(),
                resume_from_seq,
            }
        })
        .collect();
    (runs, reconciliation.lost_runs)
}

fn time_of(timestamp: Option<prost_types::Timestamp>) -> Option<OffsetDateTime> {
    timestamp
        .and_then(|t| SystemTime::try_from(t).ok())
        .map(OffsetDateTime::from)
}

/// A JSON field of a frame. A payload that is not JSON is kept as its text, so that nothing a
/// worker reported is lost.
fn json_of(bytes: &[u8]) -> Value {
    if bytes.is_empty() {
        return Value::Null;
    }
    serde_json::from_slice(bytes)
        .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(bytes).into_owned()))
}

fn event(event: v1::Event) -> IncomingEvent {
    IncomingEvent {
        seq: event.seq,
        occurred_at: time_of(event.occurred_at),
        payload: json_of(&event.payload_json),
        agent: event.agent_id,
        kind: event.kind,
        item_id: event.item_id,
        backfilled: event.backfilled,
    }
}

fn status_report(status: v1::RunStatus) -> Option<StatusReport> {
    let phase = match status.phase() {
        v1::RunPhase::Unspecified => return None,
        v1::RunPhase::Preparing => ReportedPhase::Preparing,
        v1::RunPhase::RestoringSession => ReportedPhase::RestoringSession,
        v1::RunPhase::Launching => ReportedPhase::Launching,
        v1::RunPhase::Running => ReportedPhase::Running,
        v1::RunPhase::Ending => ReportedPhase::Ending,
        v1::RunPhase::Ended => ReportedPhase::Ended,
        v1::RunPhase::Rejected => ReportedPhase::Rejected,
    };
    let blocked_reason = match status.blocked_reason() {
        v1::BlockedReason::Unspecified => None,
        v1::BlockedReason::DiskPressure => Some("disk_pressure".to_owned()),
        v1::BlockedReason::WorkspaceLimit => Some("workspace_limit".to_owned()),
        v1::BlockedReason::CheckoutBusy => Some("checkout_busy".to_owned()),
        v1::BlockedReason::CheckoutDirty => Some("checkout_dirty".to_owned()),
        v1::BlockedReason::CheckoutUnfinished => Some("checkout_unfinished".to_owned()),
        v1::BlockedReason::HostRuntimeShared => Some("host_runtime_shared".to_owned()),
        v1::BlockedReason::ContainerLoginUnsupported => {
            Some("container_login_unsupported".to_owned())
        }
    };
    let disk = if status.disk.is_empty() {
        Value::Null
    } else {
        Value::Array(status.disk.iter().map(disk_part).collect())
    };
    Some(StatusReport {
        run_id: status.run_id,
        attempt: status.attempt,
        phase,
        end: status.end.map(|end| EndReport {
            resets_at: time_of(end.resets_at),
            usage: json_of(&end.usage_json),
            reason: end.reason,
            harness_session_id: end.harness_session_id,
            error_code: end.error_code,
            error_message: end.error_message,
            retryable: end.retryable,
        }),
        reason: status.reason,
        blocked_reason,
        disk,
    })
}

fn disk_part(part: &v1::DiskPart) -> Value {
    let kind = match part.kind() {
        v1::DiskPartKind::Unspecified => "unspecified",
        v1::DiskPartKind::Mirror => "mirror",
        v1::DiskPartKind::Workspace => "workspace",
        v1::DiskPartKind::Parked => "parked",
        v1::DiskPartKind::Warm => "warm",
    };
    let at = |t: Option<prost_types::Timestamp>| {
        time_of(t).and_then(|t| {
            t.format(&time::format_description::well_known::Rfc3339)
                .ok()
        })
    };
    json!({
        "kind": kind,
        "workspace_id": part.workspace_id,
        "url": part.url,
        "bytes": part.bytes,
        "in_use": part.in_use,
        "last_used_at": at(part.last_used_at),
        "parked_at": at(part.parked_at),
    })
}

/// A stored command as the frame the worker receives.
fn encode(
    command: Command,
    environment: BTreeMap<String, String>,
    account_key: Option<String>,
) -> platform_frame::Frame {
    match command {
        Command::Assign(assign) => {
            let assign = *assign;
            let agent = |agent: gremlet_ops::runs::AgentSnapshot| v1::AgentSpec {
                agent_id: agent.agent_id,
                handle: agent.handle,
                description: agent.description,
                instructions: agent.instructions,
                model: agent.model,
                effort: agent.effort,
                tools: agent.tools,
                repositories: agent.repositories.into_iter().collect(),
                repo_access: agent.repo_access.unwrap_or_default(),
            };
            let workspace = assign.workspace;
            platform_frame::Frame::Assign(v1::Assign {
                run_id: assign.run_id,
                attempt: assign.attempt,
                issue_id: assign.issue_id,
                adapter_contract: assign.adapter_contract,
                responsible_member_id: assign.responsible_member_id,
                team: Some(v1::TeamSnapshot {
                    team_id: assign.team.team_id,
                    harness: assign.team.harness,
                    lead: Some(agent(assign.team.lead)),
                    roster: assign.team.roster.into_iter().map(agent).collect(),
                    instructions: assign
                        .team
                        .instructions
                        .into_iter()
                        .map(|(scope, text)| v1::InstructionLayer { scope, text })
                        .collect(),
                    repo_access: assign.team.repo_access,
                    repositories: assign.team.repositories.into_iter().collect(),
                    compaction_threshold_tokens: assign
                        .team
                        .compaction_threshold_tokens
                        .unwrap_or_default(),
                    disciplines: assign.team.disciplines,
                }),
                workspace: Some(v1::WorkspaceSpec {
                    workspace_id: workspace.workspace_id,
                    runtime: workspace.runtime,
                    repositories: workspace
                        .repositories
                        .into_iter()
                        .map(repository_spec)
                        .collect(),
                    checkpoint_id: workspace.checkpoint_id,
                    project_id: workspace.project_id,
                    policy: Some(v1::WorkspacePolicy {
                        mode: match workspace.mode {
                            WorkspaceMode::Worktree => v1::WorkspaceMode::Worktree,
                            WorkspaceMode::Clone => v1::WorkspaceMode::Clone,
                            WorkspaceMode::Shared => v1::WorkspaceMode::Shared,
                            WorkspaceMode::Existing => v1::WorkspaceMode::Existing,
                        }
                        .into(),
                        max_workspaces: workspace.max_workspaces.unwrap_or_default(),
                        disk_budget_bytes: workspace.disk_budget_bytes.unwrap_or_default(),
                        after_issue: match workspace.after_issue {
                            AfterIssue::Remove => v1::AfterIssue::Remove,
                            AfterIssue::KeepWarm => v1::AfterIssue::KeepWarm,
                        }
                        .into(),
                        keep_warm: workspace.keep_warm,
                        ignored_files: match workspace.ignored_files {
                            IgnoredFiles::Keep => v1::IgnoredFiles::Keep,
                            IgnoredFiles::Clean => v1::IgnoredFiles::Clean,
                        }
                        .into(),
                    }),
                }),
                session: Some(v1::SessionRef {
                    session_id: assign.session.session_id,
                    harness_session_id: assign.session.harness_session_id,
                    manifest_version: assign.session.manifest_version,
                    seed: assign.session.seed,
                }),
                accounts: assign
                    .accounts
                    .into_iter()
                    .map(|account| v1::AccountChoice {
                        api_key: if account.kind == "api_key" {
                            account_key.clone().unwrap_or_default()
                        } else {
                            String::new()
                        },
                        account_id: account.account_id,
                        harness: account.harness,
                        kind: account.kind,
                        provider: account.provider,
                    })
                    .collect(),
                input: Some(v1::RunInput {
                    items: assign
                        .input
                        .into_iter()
                        .map(|item| v1::InputItem {
                            source: item.source,
                            text: item.text,
                            comment_id: item.comment_id.unwrap_or_default(),
                            trigger_id: item.trigger_id.unwrap_or_default(),
                        })
                        .collect(),
                }),
                toolset: Some(v1::ToolsetManifest {
                    version: TOOLSET_VERSION.to_owned(),
                    tools: assign.toolset,
                    definitions: assign
                        .tool_definitions
                        .into_iter()
                        .map(|tool| v1::ToolDefinition {
                            input_schema_json: serde_json::to_vec(&tool.input_schema)
                                .unwrap_or_default(),
                            name: tool.name,
                            description: tool.description,
                        })
                        .collect(),
                }),
                caps: None,
                environment: environment.into_iter().collect(),
                context: assign.context.map(|context| v1::ContextBundle {
                    hash: context.hash.to_vec(),
                    bundle_json: context.bundle_json.into_bytes(),
                }),
                allowance: Some(v1::Allowance {
                    tokens: assign.allowance.tokens,
                    run_seconds: assign.allowance.run_seconds,
                }),
                git_identity: assign.git_identity.map(|identity| {
                    let (co_author_name, co_author_email) = identity.co_author.unwrap_or_default();
                    v1::GitIdentity {
                        author_name: identity.author_name,
                        author_email: identity.author_email,
                        co_author_name,
                        co_author_email,
                    }
                }),
                drives: assign
                    .drives
                    .into_iter()
                    .map(|drive| v1::DriveSnapshot {
                        scope: drive.scope,
                        drive_id: drive.drive_id,
                        writable: drive.writable,
                        left_out: drive.left_out,
                        files: drive
                            .files
                            .into_iter()
                            .map(|file| v1::DriveEntry {
                                sha256: file
                                    .sha256
                                    .parse::<BlobHash>()
                                    .map(|hash| hash.as_bytes().to_vec())
                                    .unwrap_or_default(),
                                path: file.path,
                                version: file.version,
                                size: file.size,
                                other_team: file.other_team,
                            })
                            .collect(),
                    })
                    .collect(),
                readable_repositories: assign
                    .readable_repositories
                    .into_iter()
                    .map(repository_spec)
                    .collect(),
            })
        }
        Command::Deliver(deliver) => platform_frame::Frame::Deliver(v1::Deliver {
            run_id: deliver.run_id,
            attempt: deliver.attempt,
            mode: match deliver.mode {
                DeliverMode::Steer => v1::DeliverMode::Steer,
                DeliverMode::Interrupt => v1::DeliverMode::Interrupt,
            }
            .into(),
            text: deliver.text,
            attachment_ids: Vec::new(),
            comment_id: deliver.comment_id,
        }),
        Command::Cancel(cancel) => platform_frame::Frame::Cancel(v1::Cancel {
            run_id: cancel.run_id,
            attempt: cancel.attempt,
            reason: match cancel.reason {
                CancelReason::Stopped => v1::CancelReason::Stopped,
                CancelReason::Budget => v1::CancelReason::Budget,
                CancelReason::Fenced => v1::CancelReason::Fenced,
                CancelReason::Migrating => v1::CancelReason::Migrating,
            }
            .into(),
            grace: prost_types::Duration::try_from(Duration::from_millis(cancel.grace_ms)).ok(),
        }),
        Command::PermissionDecision(decision) => {
            platform_frame::Frame::PermissionDecision(v1::PermissionDecision {
                run_id: decision.run_id,
                attempt: decision.attempt,
                request_id: decision.request_id,
                allow: decision.allow,
                message: decision.message,
                decided_by: decision.decided_by,
                rule: decision.rule,
                approval_id: decision.approval_id,
            })
        }
        Command::DestroyWorkspace(destroy) => {
            platform_frame::Frame::WorkspaceCommand(v1::WorkspaceCommand {
                workspace_id: destroy.workspace_id,
                action: v1::WorkspaceAction::Destroy.into(),
                spec: None,
                checkpoint_id: String::new(),
            })
        }
        Command::CheckpointWorkspace(checkpoint) => {
            platform_frame::Frame::WorkspaceCommand(v1::WorkspaceCommand {
                workspace_id: checkpoint.workspace_id,
                action: v1::WorkspaceAction::Checkpoint.into(),
                spec: None,
                checkpoint_id: String::new(),
            })
        }
        Command::RestoreWorkspace(restore) => {
            platform_frame::Frame::WorkspaceCommand(v1::WorkspaceCommand {
                workspace_id: restore.workspace_id,
                action: v1::WorkspaceAction::Restore.into(),
                spec: None,
                checkpoint_id: restore.checkpoint_id,
            })
        }
        Command::Prefetch(prefetch) => {
            platform_frame::Frame::WorkspaceCommand(v1::WorkspaceCommand {
                workspace_id: String::new(),
                action: v1::WorkspaceAction::Prefetch.into(),
                spec: Some(v1::WorkspaceSpec {
                    project_id: prefetch.project_id,
                    repositories: prefetch
                        .repositories
                        .into_iter()
                        .map(repository_spec)
                        .collect(),
                    ..v1::WorkspaceSpec::default()
                }),
                checkpoint_id: String::new(),
            })
        }
        Command::ToolResult(result) => platform_frame::Frame::ToolResult(v1::ToolResult {
            run_id: result.run_id,
            attempt: result.attempt,
            call_id: result.call_id,
            is_error: result.is_error,
            content_json: serde_json::to_vec(&result.content).unwrap_or_default(),
            retryable: result.retryable,
        }),
    }
}

fn repository_spec(repository: RepositorySpec) -> v1::RepositorySpec {
    v1::RepositorySpec {
        url: repository.url,
        base_ref: repository.base_ref,
        branch: String::new(),
        path: repository.path,
        repository_id: repository.repository_id,
        fetch: fetch_shape(repository.fetch).into(),
        depth: repository.depth.unwrap_or_default(),
        sparse_paths: repository.sparse_paths,
        brokered: repository.brokered,
        name: repository.name,
    }
}

fn fetch_shape(fetch: FetchShape) -> v1::FetchShape {
    match fetch {
        FetchShape::Full => v1::FetchShape::Full,
        FetchShape::Blobless => v1::FetchShape::Blobless,
        FetchShape::Shallow => v1::FetchShape::Shallow,
    }
}
