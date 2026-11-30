//! Drive one run attempt: read the adapter's output to the end, record it, and let a test hook
//! react to each output with actions on the session.

use std::io::Write;
use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::Result;
use futures::StreamExt;

use crate::contract::*;
use crate::process::signal_group;

#[derive(Debug, Clone)]
pub enum Action {
    Deliver(String, DeliverMode),
    Interrupt,
    Answer(PermissionId, PermissionDecision),
    /// SIGKILL the harness's process group, as a crash would.
    Kill,
}

#[derive(Debug, Default)]
pub struct RunLog {
    pub outputs: Vec<(Duration, AdapterOutput)>,
    pub ended: Option<EndReport>,
    pub deliveries: Vec<(Duration, DeliverMode, Delivery)>,
    pub interrupt_sent: Option<Duration>,
    pub interrupt_returned: Option<Duration>,
    pub ended_at: Option<Duration>,
    pub killed: bool,
    pub timed_out: bool,
    pub errors: Vec<String>,
}

impl RunLog {
    pub fn events(&self) -> impl Iterator<Item = &Event> {
        self.outputs.iter().filter_map(|(_, o)| match o {
            AdapterOutput::Event(e) => Some(e),
            _ => None,
        })
    }
    pub fn deltas(&self) -> impl Iterator<Item = &Delta> {
        self.outputs.iter().filter_map(|(_, o)| match o {
            AdapterOutput::Delta(d) => Some(d),
            _ => None,
        })
    }
    pub fn permissions(&self) -> impl Iterator<Item = &PermissionRequest> {
        self.outputs.iter().filter_map(|(_, o)| match o {
            AdapterOutput::Permission(p) => Some(p),
            _ => None,
        })
    }
    /// All message text of one agent, in order.
    pub fn text_of(&self, pick: impl Fn(&AgentRef) -> bool) -> String {
        let mut out = String::new();
        for e in self.events() {
            if let EventKind::Message { text, .. } = &e.kind {
                if pick(&e.agent) {
                    out.push_str(text);
                    out.push('\n');
                }
            }
        }
        out
    }
    pub fn lead_text(&self) -> String {
        self.text_of(|a| a.is_lead())
    }
    pub fn tool_calls(&self) -> Vec<&Event> {
        self.events().filter(|e| matches!(e.kind, EventKind::ToolCall { .. })).collect()
    }
    pub fn tool_results(&self) -> Vec<&Event> {
        self.events().filter(|e| matches!(e.kind, EventKind::ToolResult { .. })).collect()
    }
    pub fn usage(&self) -> UsageTotals {
        let mut t = UsageTotals::default();
        for e in self.events() {
            if let EventKind::Usage(u) = &e.kind {
                t.add(u);
            }
        }
        t
    }
    pub fn subagents(&self) -> Vec<AgentRef> {
        let mut seen: Vec<AgentRef> = Vec::new();
        for e in self.events() {
            if !e.agent.is_lead() && !seen.contains(&e.agent) {
                seen.push(e.agent.clone());
            }
        }
        seen
    }
    pub fn emitted_index(&self) -> EmittedIndex {
        let mut idx = EmittedIndex::default();
        for e in self.events() {
            if let Some(id) = &e.item_id {
                idx.insert(&e.agent, id);
            }
        }
        idx
    }
    pub fn reason(&self) -> Option<&EndReason> {
        self.ended.as_ref().map(|e| &e.reason)
    }
}

/// Read the session's output until Ended, the stream closing, or the timeout.
/// A permission request the hook does not answer is allowed, which is the spike's stand-in for
/// the worker's rule engine (section 3.8): everything inside the workspace is allowed.
pub async fn drive(
    session: &mut Box<dyn HarnessSession>,
    events_path: &Path,
    timeout: Duration,
    mut hook: impl FnMut(&AdapterOutput, &RunLog) -> Vec<Action>,
) -> Result<RunLog> {
    let mut log = RunLog::default();
    let mut file = std::fs::OpenOptions::new().create(true).append(true).open(events_path)?;
    let mut stream = session.events();
    let started = Instant::now();
    loop {
        let remaining = timeout.saturating_sub(started.elapsed());
        let next = match tokio::time::timeout(remaining, stream.next()).await {
            Err(_) => {
                log.timed_out = true;
                break;
            }
            Ok(None) => break,
            Ok(Some(o)) => o,
        };
        let at = started.elapsed();
        writeln!(file, "{}", serde_json::json!({"t_ms": at.as_millis() as u64, "o": &next}))?;
        let mut actions = hook(&next, &log);
        if let AdapterOutput::Permission(p) = &next {
            let answered = actions.iter().any(|a| matches!(a, Action::Answer(id, _) if *id == p.id));
            if !answered {
                actions.push(Action::Answer(p.id.clone(), PermissionDecision::Allow));
            }
        }
        let ended = matches!(next, AdapterOutput::Ended(_));
        if let AdapterOutput::Ended(report) = &next {
            log.ended = Some(report.clone());
            log.ended_at = Some(at);
        }
        log.outputs.push((at, next));
        if ended {
            break;
        }
        for action in actions {
            let at = started.elapsed();
            writeln!(file, "{}", serde_json::json!({"t_ms": at.as_millis() as u64, "action": format!("{action:?}")}))?;
            let result = match action {
                Action::Deliver(text, mode) => session.deliver(Message { text }, mode).await.map(|d| {
                    log.deliveries.push((started.elapsed(), mode, d));
                }),
                Action::Interrupt => {
                    log.interrupt_sent = Some(at);
                    let r = session.interrupt().await;
                    log.interrupt_returned = Some(started.elapsed());
                    r
                }
                Action::Answer(id, decision) => session.answer_permission(id, decision).await,
                Action::Kill => {
                    if let Some(pid) = session.pid() {
                        signal_group(pid, libc::SIGKILL);
                        log.killed = true;
                    }
                    Ok(())
                }
            };
            if let Err(e) = result {
                log.errors.push(format!("{e:#}"));
            }
        }
    }
    Ok(log)
}
