//! Tests S1 to S8 of docs/architecture.md section 17.1, written once against the contract.
//! Each test writes `<results>/<machine>/<harness>/<test>.json` and the event log of every run.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};

use crate::bundle;
use crate::checkpoint;
use crate::contract::*;
use crate::drive::{drive, Action, RunLog};
use crate::layout::{IssueState, Spike};
use crate::owner;
use crate::profile::SpikeAdapter;
use crate::report::TestReport;

/// The issue S1 to S6 share: one session that grows test by test and is then moved.
pub const MAIN: &str = "main";

/// What a test can set for one run beyond the prompt.
#[derive(Debug, Clone, Default)]
pub struct RunOpts {
    /// A workspace root other than the spike's own for the issue.
    pub workspace: Option<PathBuf>,
    pub team: Option<TeamSnapshot>,
    pub context: ContextSpec,
}

pub struct Runner<'a> {
    pub spike: Spike,
    pub adapter: &'a dyn SpikeAdapter,
    pub install: Installation,
    /// The account label to use instead of the adapter's first account (S9 runs S1 to S7 again).
    pub account_label: Option<String>,
    run_counter: std::cell::Cell<u32>,
}

pub fn nonce(word: &str) -> String {
    let n = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    format!("{word}-{:06x}", (n / 1000) as u64 % 0xffffff)
}

pub(crate) fn contains_ci(hay: &str, needle: &str) -> bool {
    hay.to_lowercase().contains(&needle.to_lowercase())
}

pub(crate) fn short(s: &str, n: usize) -> String {
    let s = s.trim().replace('\n', " ");
    if s.chars().count() <= n { s } else { format!("{}…", s.chars().take(n).collect::<String>()) }
}

impl<'a> Runner<'a> {
    pub fn new(spike: Spike, adapter: &'a dyn SpikeAdapter, install: Installation, account_label: Option<String>) -> Self {
        Runner { spike, adapter, install, account_label, run_counter: std::cell::Cell::new(0) }
    }

    pub fn harness(&self) -> String {
        self.adapter.descriptor().name
    }

    /// The issue key, separated per account so that S9's logins get sessions of their own.
    pub fn issue(&self, base: &str) -> String {
        match &self.account_label {
            None => base.to_string(),
            Some(l) => format!("{base}-{l}"),
        }
    }

    pub fn account(&mut self) -> Result<Account> {
        let label = self.account_label.clone();
        self.spike.account(self.adapter, label.as_deref())
    }

    pub fn report(&self, test: &str, account: &str) -> TestReport {
        let mut r = TestReport::new(test, &self.harness(), &self.install.version, &self.spike.machine, account);
        for w in self.adapter.workarounds() {
            if w.tests.contains(&test) || w.tests.contains(&"*") || (test.starts_with("S6") && w.tests.contains(&"S6")) {
                r.workarounds.push(w.text.to_string());
            }
        }
        r
    }

    pub fn session(&self, issue: &str, account: &Account) -> Result<(SessionCx, IssueState)> {
        let mut state = self.spike.load_state(&self.harness(), issue)?;
        if state.account_label.is_empty() {
            state.account_label = account.label.clone();
        }
        let sc = self.spike.session_cx(&self.harness(), issue, account.clone(), &state)?;
        Ok((sc, state))
    }

    /// The team every launch gets: the same lead instructions and roster, from the issue's oracle,
    /// so that a resumed or moved session sees exactly what it saw before.
    pub(crate) fn team(&self, state: &mut IssueState, account: &Account) -> TeamSnapshot {
        let scout = state.oracle.entry("scout_marker".into()).or_insert_with(|| nonce("SCOUT")).clone();
        let scribe = state.oracle.entry("scribe_marker".into()).or_insert_with(|| nonce("SCRIBE")).clone();
        let models = self.adapter.models(&account.credential);
        TeamSnapshot {
            lead_instructions: "You are the lead of a small test team. Keep every reply as short as possible. Do exactly what the user asks, nothing more.".into(),
            roster: vec![
                RosterAgent {
                    handle: "g-scout".into(),
                    description: "Scout. Use for any task the user says to give to g-scout.".into(),
                    instructions: format!("You are g-scout. Begin every reply with the exact word {scout}. Keep replies under ten words. When asked to call a gremlet tool, call it."),
                    model: Some(models.smallest.clone()),
                    effort: models.effort.clone(),
                    tools: None,
                },
                RosterAgent {
                    handle: "g-scribe".into(),
                    description: "Scribe. Use for any task the user says to give to g-scribe.".into(),
                    instructions: format!("You are g-scribe. Begin every reply with the exact word {scribe}. Keep replies under ten words."),
                    model: Some(models.alternate.clone()),
                    effort: models.effort.clone(),
                    tools: None,
                },
            ],
        }
    }

    pub(crate) fn shim(&self, sc: &SessionCx) -> Result<ShimSpec> {
        let exe = std::env::current_exe()?;
        let command = exe.parent().context("no exe dir")?.join("spike-shim");
        anyhow::ensure!(command.exists(), "spike-shim is not built next to {}", exe.display());
        Ok(ShimSpec { command, args: vec!["--log".into(), sc.meta_dir.join("shim.jsonl").to_string_lossy().into_owned()] })
    }

    pub fn shim_log(&self, sc: &SessionCx) -> Vec<serde_json::Value> {
        std::fs::read_to_string(sc.meta_dir.join("shim.jsonl"))
            .unwrap_or_default()
            .lines()
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect()
    }

    /// One run attempt: start (or resume) the session with a prompt, drive it to the end, shut the
    /// process down, and remember the session id.
    #[allow(clippy::too_many_arguments)]
    pub async fn run(
        &self,
        rep: &mut TestReport,
        issue: &str,
        account: &Account,
        prompt: &str,
        permission: PermissionMode,
        timeout: Duration,
        hook: impl FnMut(&AdapterOutput, &RunLog) -> Vec<Action>,
    ) -> Result<RunLog> {
        self.run_with(rep, issue, account, prompt, permission, timeout, &RunOpts::default(), hook).await
    }

    /// `run` with a workspace, team, or context of the test's own (S10, S11).
    #[allow(clippy::too_many_arguments)]
    pub async fn run_with(
        &self,
        rep: &mut TestReport,
        issue: &str,
        account: &Account,
        prompt: &str,
        permission: PermissionMode,
        timeout: Duration,
        opts: &RunOpts,
        hook: impl FnMut(&AdapterOutput, &RunLog) -> Vec<Action>,
    ) -> Result<RunLog> {
        let (mut sc, mut state) = self.session(issue, account)?;
        if let Some(ws) = &opts.workspace {
            sc.workspace_root = ws.canonicalize()?;
        }
        let team = match &opts.team {
            Some(t) => t.clone(),
            None => self.team(&mut state, account),
        };
        let models = self.adapter.models(&account.credential);
        self.run_counter.set(self.run_counter.get() + 1);
        let tag = format!("{}-{}", rep.test, self.run_counter.get());
        let run_dir = sc.meta_dir.join("runs").join(format!("{}-{tag}", self.spike.machine));
        let cx = RunCx {
            shim: Some(self.shim(&sc)?),
            session: sc,
            run_dir: run_dir.clone(),
            team,
            permission,
            model: models.smallest.clone(),
            effort: models.effort.clone(),
            context: opts.context.clone(),
        };
        let resumed = cx.session.harness_session_id.clone();
        let results = self.spike.results_dir(&self.harness());
        std::fs::create_dir_all(&results)?;
        let events_path = results.join(format!("{tag}.events.jsonl"));
        let _ = std::fs::remove_file(&events_path);
        rep.prompts += 1;
        let mut session = self.adapter.start(&cx, Input::Prompt(prompt.to_string())).await?;
        let log = drive(&mut session, &events_path, timeout, hook).await;
        let _ = session.shutdown(Duration::from_secs(5)).await;
        let log = log?;
        rep.prompts += log.deliveries.iter().filter(|d| d.2 == Delivery::Accepted).count() as u32;
        let usage = log.ended.as_ref().map(|e| e.usage.clone()).unwrap_or_else(|| log.usage());
        rep.usage.merge(&usage);
        if let Some(end) = &log.ended {
            if !end.harness_session_id.is_empty() {
                state.harness_session_id = Some(end.harness_session_id.clone());
            }
        }
        state.history.push(format!(
            "{} {tag} resumed={} ended={:?}",
            self.spike.machine,
            resumed.as_deref().unwrap_or("-"),
            log.reason()
        ));
        self.spike.save_state(&self.harness(), issue, &state)?;
        rep.note(format!("{tag}: {} events, ended {:?} after {:?}, run dir {}", log.outputs.len(), log.reason(), log.ended_at, run_dir.display()));
        for e in &log.errors {
            rep.note(format!("{tag}: action error: {e}"));
        }
        Ok(log)
    }

    pub(crate) fn is_shell(&self, name: &str) -> bool {
        let n = name.to_lowercase();
        self.adapter.shell_tool_names().iter().any(|s| n == *s)
    }

    fn is_shell_call(&self, o: &AdapterOutput) -> bool {
        matches!(o, AdapterOutput::Event(Event { kind: EventKind::ToolCall { name, .. }, agent: AgentRef::Lead, .. }) if self.is_shell(name))
    }

    pub(crate) fn finish(&self, mut rep: TestReport, started: Instant) -> Result<TestReport> {
        rep.duration_s = started.elapsed().as_secs_f64();
        rep.finish();
        rep.write(&self.spike.results_dir(&self.harness()))?;
        rep.print();
        Ok(rep)
    }

    pub(crate) fn owner_snapshot(&self) -> owner::Snapshot {
        owner::snapshot(&self.adapter.owner_paths(&self.spike.host))
    }

    pub(crate) fn owner_check(&self, rep: &mut TestReport, before: &owner::Snapshot) {
        let after = self.owner_snapshot();
        let changes = owner::diff(before, &after);
        let config: Vec<_> = changes.iter().filter(|c| c.kind != owner::OwnerKind::Volatile).collect();
        let volatile: Vec<_> = changes.iter().filter(|c| c.kind == owner::OwnerKind::Volatile).collect();
        rep.check(
            "owner configuration unchanged",
            config.is_empty(),
            if config.is_empty() {
                format!("{} configuration and credential-store files compared by hash and mtime", after.values().filter(|e| e.kind != owner::OwnerKind::Volatile).count())
            } else {
                config.iter().map(|c| format!("{} {}", c.change, c.path.display())).collect::<Vec<_>>().join("; ")
            },
        );
        rep.info(
            "owner volatile state",
            volatile.is_empty(),
            if volatile.is_empty() { "no cache, log, or runtime file of the member changed".to_string() } else { volatile.iter().take(12).map(|c| format!("{} {}", c.change, c.path.display())).collect::<Vec<_>>().join("; ") },
        );
    }

    // ---------------------------------------------------------------- S1

    pub async fn s1(&mut self) -> Result<TestReport> {
        let started = Instant::now();
        let account = self.account()?;
        let mut rep = self.report("S1", &account.label);
        let issue = self.issue(MAIN);
        let harness = self.harness();
        // S1 starts the issue's session from nothing.
        let _ = std::fs::remove_file(self.spike.state_path(&harness, &issue));
        let mut state = IssueState::default();
        let word = nonce("kiwi");
        state.oracle.insert("note_word".into(), word.clone());
        self.spike.save_state(&harness, &issue, &state)?;
        let prompt = format!("Use your shell tool twice: first run `echo {word} > note.txt`, then run `cat note.txt`. Then reply with the file's content and nothing else.");
        let log = self.run(&mut rep, &issue, &account, &prompt, PermissionMode::Ask, Duration::from_secs(240), |_, _| vec![]).await?;
        let caps = self.adapter.descriptor().capabilities;
        let calls = log.tool_calls();
        let results = log.tool_results();
        let messages = log.events().filter(|e| matches!(e.kind, EventKind::Message { .. })).count();
        let usages = log.events().filter(|e| matches!(e.kind, EventKind::Usage(_))).count();
        let deltas = log.deltas().filter(|d| d.kind == DeltaKind::Text).count();
        let finals = log.events().filter(|e| matches!(e.kind, EventKind::Message { is_final: true, .. }) && e.agent.is_lead()).count();
        rep.check("message events", messages >= 1, format!("{messages} message events, {finals} marked final"));
        rep.check("tool.call events", calls.len() >= 2, calls.iter().map(|e| match &e.kind { EventKind::ToolCall { name, input, .. } => format!("{name} {}", short(&input.to_string(), 60)), _ => String::new() }).collect::<Vec<_>>().join(" | "));
        rep.check("tool.result events", results.len() >= 2, format!("{} results; item ids pair with calls: {}", results.len(), pairs_ok(&log)));
        rep.check("usage events", usages >= 1, format!("{usages} usage events; totals {:?}", log.ended.as_ref().map(|e| &e.usage)));
        rep.check("end reason", matches!(log.reason(), Some(EndReason::Completed)), format!("{:?}", log.reason()));
        rep.check("text deltas where the harness has them", !caps.text_deltas || deltas > 0, format!("{deltas} text deltas; declared {}", caps.text_deltas));
        let text = log.lead_text();
        rep.check("answer carries the file content", contains_ci(&text, &word), short(&text, 120));
        let ws_file = self.spike.workspace_root(&harness, &issue).join("note.txt");
        rep.check("the file exists in the workspace", std::fs::read_to_string(&ws_file).map(|s| s.contains(&word)).unwrap_or(false), ws_file.display().to_string());
        rep.info("session id reported at end", log.ended.as_ref().map(|e| !e.harness_session_id.is_empty()).unwrap_or(false), log.ended.as_ref().map(|e| e.harness_session_id.clone()).unwrap_or_default());
        let unmapped = log.events().filter(|e| matches!(e.kind, EventKind::Raw { .. })).count();
        rep.info("unmapped native events kept as raw", true, format!("{unmapped}"));
        self.finish(rep, started)
    }

    // ---------------------------------------------------------------- S2

    pub async fn s2(&mut self) -> Result<TestReport> {
        let started = Instant::now();
        let account = self.account()?;
        let mut rep = self.report("S2", &account.label);
        let issue = self.issue(MAIN);
        let state = self.spike.load_state(&self.harness(), &issue)?;
        let Some(word) = state.oracle.get("note_word").cloned() else {
            rep.blocked_reason = Some("S1 has not run for this issue".into());
            return self.finish(rep, started);
        };
        let ask = "Without using any tool: what word did note.txt contain? Reply with the word only.";
        let log = self.run(&mut rep, &issue, &account, ask, PermissionMode::Ask, Duration::from_secs(180), |_, _| vec![]).await?;
        let text = log.lead_text();
        rep.check("resume in a new process remembers the first turn", contains_ci(&text, &word), short(&text, 100));
        rep.check("resumed run completed", matches!(log.reason(), Some(EndReason::Completed)), format!("{:?}", log.reason()));

        let mut killed_once = false;
        let kill_prompt = "Use your shell tool to run `sleep 30`, then reply DONE.";
        let shell = |o: &AdapterOutput| self.is_shell_call(o);
        let log = self
            .run(&mut rep, &issue, &account, kill_prompt, PermissionMode::Ask, Duration::from_secs(120), |o, _| {
                if !killed_once && shell(o) {
                    killed_once = true;
                    vec![Action::Kill]
                } else {
                    vec![]
                }
            })
            .await?;
        rep.check("process killed mid-turn", log.killed, format!("killed={} ended={:?}", log.killed, log.reason()));

        let ask = "Your previous command was interrupted; do not run it again. Without using any tool: what word did note.txt contain? Reply with the word only.";
        let log = self.run(&mut rep, &issue, &account, ask, PermissionMode::Ask, Duration::from_secs(180), |_, _| vec![]).await?;
        let text = log.lead_text();
        rep.check("resume after a kill remembers the first turn", contains_ci(&text, &word), short(&text, 100));
        rep.check("run after the kill completed", matches!(log.reason(), Some(EndReason::Completed)), format!("{:?}", log.reason()));
        self.finish(rep, started)
    }

    // ---------------------------------------------------------------- S3

    pub async fn s3(&mut self) -> Result<TestReport> {
        let started = Instant::now();
        let account = self.account()?;
        let mut rep = self.report("S3", &account.label);
        let issue = self.issue(MAIN);

        let prompt = "Use your shell tool to run `sleep 10`. When it has finished, reply with the single word APPLE.";
        let mut steered = false;
        let shell = |o: &AdapterOutput| self.is_shell_call(o);
        let log = self
            .run(&mut rep, &issue, &account, prompt, PermissionMode::Ask, Duration::from_secs(180), |o, _| {
                if !steered && shell(o) {
                    steered = true;
                    vec![Action::Deliver("Change of plan: when the command has finished, reply with the single word BANANA instead.".into(), DeliverMode::Steer)]
                } else {
                    vec![]
                }
            })
            .await?;
        let delivery = log.deliveries.first().map(|d| d.2);
        rep.check("steer accepted while the tool runs", delivery == Some(Delivery::Accepted), format!("{delivery:?}"));
        let ack = log.outputs.iter().position(|(_, o)| matches!(o, AdapterOutput::Event(Event { kind: EventKind::SteerAccepted { .. }, .. })));
        let end = log.outputs.iter().position(|(_, o)| matches!(o, AdapterOutput::Ended(_)));
        rep.check("steer.accepted inside the same run, before it ended", ack.is_some() && end.map(|e| ack.unwrap() < e).unwrap_or(false), format!("steer.accepted at output {ack:?}, ended at {end:?}"));
        let text = log.lead_text();
        rep.check("the steer changed the outcome", contains_ci(&text, "banana") && !contains_ci(&text, "apple"), short(&text, 100));
        rep.check("steered run completed", matches!(log.reason(), Some(EndReason::Completed)), format!("{:?}", log.reason()));

        // Not a bare `sleep 60`: Claude Code 2.1.286 refuses a standalone long sleep as a tool error.
        let prompt = "Use your shell tool to run exactly `python3 -c 'import time; time.sleep(60)'`, then reply DONE.";
        let mut interrupted = false;
        let log = self
            .run(&mut rep, &issue, &account, prompt, PermissionMode::Ask, Duration::from_secs(120), |o, _| {
                if !interrupted && shell(o) {
                    interrupted = true;
                    vec![Action::Interrupt]
                } else {
                    vec![]
                }
            })
            .await?;
        let latency = match (log.interrupt_sent, log.ended_at) {
            (Some(s), Some(e)) => Some(e.saturating_sub(s)),
            _ => None,
        };
        rep.check("interrupt ends the step within two seconds", latency.map(|l| l <= Duration::from_secs(2)).unwrap_or(false), format!("{latency:?}"));
        rep.check("end reason is interrupted", matches!(log.reason(), Some(EndReason::Interrupted)), format!("{:?}", log.reason()));

        let log = self.run(&mut rep, &issue, &account, "Reply with the single word RESUMED.", PermissionMode::Ask, Duration::from_secs(120), |_, _| vec![]).await?;
        let text = log.lead_text();
        rep.check("the session is resumable after the interrupt", contains_ci(&text, "resumed") && matches!(log.reason(), Some(EndReason::Completed)), short(&text, 80));
        self.finish(rep, started)
    }

    // ---------------------------------------------------------------- S4

    pub async fn s4(&mut self) -> Result<TestReport> {
        let started = Instant::now();
        let account = self.account()?;
        let mut rep = self.report("S4", &account.label);
        let issue = self.issue(MAIN);
        let before = self.owner_snapshot();
        let prompt = "Give the task \"say hello\" to the subagent g-scout, and then the same task to the subagent g-scribe. Wait for both, then reply with both of their answers verbatim.";
        let log = self.run(&mut rep, &issue, &account, prompt, PermissionMode::Ask, Duration::from_secs(420), |_, _| vec![]).await?;
        let (sc, state) = self.session(&issue, &account)?;
        let scout = state.oracle.get("scout_marker").cloned().unwrap_or_default();
        let scribe = state.oracle.get("scribe_marker").cloned().unwrap_or_default();
        rep.check("run completed", matches!(log.reason(), Some(EndReason::Completed)), format!("{:?}", log.reason()));

        let subs = log.subagents();
        let handles: Vec<String> = subs.iter().map(|a| a.handle().unwrap_or("?").to_string()).collect();
        rep.check("two subagents attributed in the stream", subs.len() >= 2, handles.join(", "));
        for (handle, marker) in [("g-scout", &scout), ("g-scribe", &scribe)] {
            let text = log.text_of(|a| a.handle() == Some(handle));
            rep.check(&format!("{handle} ran with its own instructions (stream)"), contains_ci(&text, marker), short(&text, 80));
        }
        let started_events: Vec<String> = log
            .events()
            .filter_map(|e| match &e.kind {
                EventKind::SubagentStarted { handle, native_ref, task } => Some(format!("{}:{} task={}", handle.as_deref().unwrap_or("?"), native_ref, task.as_deref().map(|t| short(t, 30)).unwrap_or_else(|| "unavailable".into()))),
                _ => None,
            })
            .collect();
        rep.info("subagent.started events", !started_events.is_empty(), started_events.join(" | "));

        let mut models = Vec::new();
        for handle in ["g-scout", "g-scribe"] {
            let m: Vec<String> = log
                .events()
                .filter(|e| e.agent.handle() == Some(handle))
                .filter_map(|e| match &e.kind {
                    EventKind::Usage(u) => u.model.clone(),
                    _ => None,
                })
                .collect();
            models.push((handle, m.first().cloned()));
        }
        let lead_model = log.events().filter(|e| e.agent.is_lead()).find_map(|e| match &e.kind {
            EventKind::Usage(u) => u.model.clone(),
            _ => None,
        });
        let m = self.adapter.models(&account.credential);
        let differ = matches!((&models[0].1, &models[1].1), (Some(a), Some(b)) if a != b);
        rep.check(
            "each subagent ran on its own model",
            differ,
            format!("lead={lead_model:?} g-scout={:?} (roster {}) g-scribe={:?} (roster {})", models[0].1, m.smallest, models[1].1, m.alternate),
        );

        let from_files = self.adapter.backfill(&sc, &EmittedIndex::default()).await;
        match from_files {
            Err(e) => {
                rep.check("subagent transcripts recovered from the session files", false, format!("{e:#}"));
            }
            Ok(events) => {
                for (handle, marker) in [("g-scout", &scout), ("g-scribe", &scribe)] {
                    let in_files: Vec<&Event> = events.iter().filter(|e| e.agent.handle() == Some(handle) || matches!(&e.agent, AgentRef::Subagent { handle: None, .. }) ).collect();
                    let text: String = in_files.iter().filter_map(|e| match &e.kind { EventKind::Message { text, .. } => Some(text.as_str()), _ => None }).collect::<Vec<_>>().join("\n");
                    rep.check(&format!("{handle} transcript recovered from the session files"), contains_ci(&text, marker), format!("{} records attributed in the files", in_files.len()));
                }
                let missing = self.adapter.backfill(&sc, &log.emitted_index()).await.map(|v| v.len()).unwrap_or(0);
                rep.info("records in the files that the stream did not carry", true, format!("{missing} (would be emitted as backfilled)"));
            }
        }
        self.owner_check(&mut rep, &before);
        self.finish(rep, started)
    }

    // ---------------------------------------------------------------- S5

    pub async fn s5(&mut self) -> Result<TestReport> {
        let started = Instant::now();
        let account = self.account()?;
        let mut rep = self.report("S5", &account.label);
        let issue = self.issue(MAIN);
        let before = self.owner_snapshot();
        let (sc, _) = self.session(&issue, &account)?;
        let shim_before = self.shim_log(&sc).len();
        let lead_body = nonce("lead");
        let sub_body = nonce("scout");
        let prompt = format!(
            "First call the gremlet tool issue_comment yourself with body \"{lead_body}\". Then give this task to the subagent g-scout: \"Call the gremlet tool issue_comment with body {sub_body}\". Wait for it, then reply DONE."
        );
        let log = self.run(&mut rep, &issue, &account, &prompt, PermissionMode::Ask, Duration::from_secs(420), |_, _| vec![]).await?;
        rep.check("run completed", matches!(log.reason(), Some(EndReason::Completed)), format!("{:?}", log.reason()));
        let calls: Vec<serde_json::Value> = self.shim_log(&sc).into_iter().skip(shim_before).collect();
        let tool_calls: Vec<&serde_json::Value> = calls.iter().filter(|c| c["method"] == "tools/call").collect();
        let has = |b: &str| tool_calls.iter().any(|c| c["params"]["arguments"].to_string().contains(b));
        rep.check("the shim logged the lead's call", has(&lead_body), format!("{} tools/call entries", tool_calls.len()));
        rep.check("the shim logged the subagent's call", has(&sub_body), tool_calls.iter().map(|c| short(&c["params"].to_string(), 80)).collect::<Vec<_>>().join(" | "));
        let sub_call_attributed = log.events().any(|e| !e.agent.is_lead() && matches!(&e.kind, EventKind::ToolCall { origin, input, .. } if origin == "gremlet" && input.to_string().contains(&sub_body)));
        rep.info("the subagent's gremlet call is attributed to it in the stream", sub_call_attributed, String::new());
        let listed = calls.iter().any(|c| c["method"] == "tools/list");
        rep.info("the harness listed the shim's tools", listed, String::new());
        self.owner_check(&mut rep, &before);
        self.finish(rep, started)
    }

    // ---------------------------------------------------------------- S6

    /// Export the session bundle and a workspace checkpoint of one issue.
    pub async fn export(&mut self, issue: &str, out: &Path) -> Result<bundle::Manifest> {
        let account = self.account()?;
        let (sc, state) = self.session(issue, &account)?;
        let session_id = sc.harness_session_id.clone().context("the issue has no session yet")?;
        let layout = self.adapter.session_layout(&sc)?;
        if out.exists() {
            std::fs::remove_dir_all(out)?;
        }
        std::fs::create_dir_all(out)?;
        let origin = Origin {
            machine: self.spike.machine.clone(),
            os: self.spike.host.os.clone(),
            user: self.spike.host.user.clone(),
            home: self.spike.host.home.clone(),
            workspace_root: sc.workspace_root.clone(),
            account_home: sc.account.home.clone(),
            meta_dir: sc.meta_dir.clone(),
            harness: self.harness(),
            harness_version: self.install.version.clone(),
            harness_session_id: session_id,
            session_key: sc.session_key.clone(),
        };
        let manifest = bundle::export(&sc, &layout, origin, state.oracle.clone(), state.history.clone(), out)?;
        let head = checkpoint::create(&sc.workspace_root, &sc.meta_dir.join("shadow.git"), &out.join("checkpoint.bundle"))?;
        std::fs::write(out.join("checkpoint.txt"), &head)?;
        Ok(manifest)
    }

    /// Restore an exported bundle and checkpoint as this machine's copy of `issue`.
    pub async fn import(&mut self, issue: &str, dir: &Path) -> Result<ImportReport> {
        let account = self.account()?;
        let (bundle, manifest) = bundle::load(dir)?;
        let harness = self.harness();
        // A fresh copy: whatever this machine had for the issue is moved aside (section 6.3).
        let meta = self.spike.meta_dir(&harness, issue);
        if meta.exists() {
            let aside = meta.with_extension(format!("aside-{}", SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs()));
            std::fs::rename(&meta, aside)?;
        }
        let ws = self.spike.workspace_root(&harness, issue);
        if ws.exists() && self.spike.workspace_override.is_none() {
            let aside = ws.with_extension(format!("aside-{}", SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs()));
            std::fs::rename(&ws, aside)?;
        }
        let state = IssueState { harness_session_id: None, account_label: account.label.clone(), oracle: manifest.oracle.clone(), history: manifest.history.clone() };
        let mut sc = self.spike.session_cx(&harness, issue, account, &state)?;
        let head = checkpoint::restore(&dir.join("checkpoint.bundle"), &sc.workspace_root, &sc.meta_dir.join("shadow.git"))?;
        let mut report = self.adapter.import_session(&sc, &bundle).await?;
        report.notes.push(format!("workspace checkpoint {head} restored at {}", sc.workspace_root.display()));
        sc.harness_session_id = Some(report.harness_session_id.clone());
        let mut state = state;
        state.harness_session_id = Some(report.harness_session_id.clone());
        state.oracle.insert("moved_from_root".into(), manifest.origin.workspace_root.to_string_lossy().into_owned());
        state.oracle.insert("moved_from_machine".into(), manifest.origin.machine.clone());
        state.history.push(format!("{} imported from machine {} ({})", self.spike.machine, manifest.origin.machine, manifest.origin.workspace_root.display()));
        self.spike.save_state(&harness, issue, &state)?;
        std::fs::write(sc.meta_dir.join("import-report.json"), serde_json::to_vec_pretty(&report)?)?;
        std::fs::write(sc.meta_dir.join("imported-manifest.json"), serde_json::to_vec_pretty(&bundle::snapshot(&sc, &self.adapter.session_layout(&sc)?)?)?)?;
        Ok(report)
    }

    /// The second half of S6, on the target machine after `import`.
    pub async fn s6_resume(&mut self, issue: &str, direction: &str) -> Result<TestReport> {
        let started = Instant::now();
        let account = self.account()?;
        let mut rep = self.report(&format!("S6-{direction}"), &account.label);
        let (sc, state) = self.session(issue, &account)?;
        let word = state.oracle.get("note_word").cloned().unwrap_or_default();
        let scout = state.oracle.get("scout_marker").cloned().unwrap_or_default();
        let old_root = state.oracle.get("moved_from_root").cloned().unwrap_or_default();
        let import: ImportReport = serde_json::from_slice(&std::fs::read(sc.meta_dir.join("import-report.json")).context("run import first")?)?;
        for r in &import.rewritten {
            rep.note(format!("rewritten: {r}"));
        }
        for r in &import.not_carried {
            rep.note(format!("not carried: {r}"));
        }
        for r in &import.notes {
            rep.note(format!("import: {r}"));
        }
        let imported: Vec<bundle::ManifestFile> = serde_json::from_slice(&std::fs::read(sc.meta_dir.join("imported-manifest.json"))?)?;
        let moved_line = nonce("moved");
        let notice = format!(
            "[Gremlet] This session moved to another machine. The workspace root was {old_root} and is now {}. Files are at the same relative paths; rebase any absolute path from earlier messages.",
            sc.workspace_root.display()
        );
        let prompt = format!(
            "{notice}\n\n1. Without tools: what word did note.txt contain in our first turn?\n2. With your shell tool, append the line {moved_line} to note.txt in the workspace root.\n3. Give the task \"say hello\" to the subagent g-scout and wait for it.\nThen reply with the word from step 1 and g-scout's answer."
        );
        let log = self.run(&mut rep, issue, &account, &prompt, PermissionMode::Ask, Duration::from_secs(420), |_, _| vec![]).await?;
        rep.check("run completed", matches!(log.reason(), Some(EndReason::Completed)), format!("{:?}", log.reason()));
        let text = log.lead_text();
        rep.check("the lead recalls the earlier turns", contains_ci(&text, &word), short(&text, 120));
        let scout_text = log.text_of(|a| a.handle() == Some("g-scout"));
        rep.check("a subagent can be called again", contains_ci(&scout_text, &scout) || (!log.subagents().is_empty() && contains_ci(&text, &scout)), short(&scout_text, 80));
        let note = std::fs::read_to_string(sc.workspace_root.join("note.txt")).unwrap_or_default();
        rep.check("the file edit applied at the new path", note.contains(&moved_line) && note.contains(&word), format!("{}: {}", sc.workspace_root.join("note.txt").display(), short(&note, 80)));
        let old_path_tries: Vec<String> = log
            .tool_calls()
            .iter()
            .filter_map(|e| match &e.kind {
                EventKind::ToolCall { input, .. } if !old_root.is_empty() && input.to_string().contains(&old_root) => Some(short(&input.to_string(), 80)),
                _ => None,
            })
            .collect();
        rep.info("tool calls that used the old root", old_path_tries.is_empty(), if old_path_tries.is_empty() { "none".into() } else { old_path_tries.join(" | ") });
        let layout = self.adapter.session_layout(&sc)?;
        let changes = bundle::changes_since(&sc, &layout, &imported)?;
        let grew = changes.iter().any(|c| c.change == "appended" || c.change == "new");
        rep.check(
            "the session keeps syncing (its files grew after the restore)",
            grew,
            changes.iter().map(|c| format!("{}:{} {}", match c.root { BundleRoot::AccountHome => "home", BundleRoot::Meta => "meta" }, c.rel.display(), c.change)).collect::<Vec<_>>().join("; "),
        );
        let rewritten = changes.iter().filter(|c| c.change == "rewritten").count();
        rep.info("restored files only appended to", rewritten == 0, format!("{rewritten} rewritten in place"));
        self.finish(rep, started)
    }

    // ---------------------------------------------------------------- S7

    pub async fn s7(&mut self) -> Result<TestReport> {
        let started = Instant::now();
        let account = self.account()?;
        let mut rep = self.report("S7", &account.label);
        let status = self.adapter.account_status(&self.spike.host, &account).await;
        match &status {
            Ok(s) => {
                rep.check("signed-in identity readable without a turn", s.signed_in && s.identity_hint.is_some(), format!("signed_in={} identity={} plan={:?}", s.signed_in, s.identity_hint.as_deref().map(redact_identity).unwrap_or_default(), s.plan));
                rep.check(
                    "limit state readable without a turn",
                    !s.limits.is_empty(),
                    s.limits.iter().map(|l| format!("{} used={:?} resets={:?} status={:?}", l.name, l.used_fraction, l.resets_at, l.status)).collect::<Vec<_>>().join(" | "),
                );
                for n in &s.notes {
                    rep.note(format!("status: {n}"));
                }
            }
            Err(e) => {
                rep.check("account status", false, format!("{e:#}"));
            }
        }
        let key_specs: Vec<_> = self.adapter.accounts().into_iter().filter(|a| a.key_env.is_some()).collect();
        if key_specs.is_empty() {
            rep.check("API-key run", false, "the adapter declares no API-key account");
            return self.finish(rep, started);
        }
        let spec = &key_specs[0];
        let key_account = match self.spike.account(self.adapter, Some(spec.label)) {
            Ok(a) => a,
            Err(e) => {
                rep.blocked_reason = Some(format!("API-key half: {e:#}"));
                return self.finish(rep, started);
            }
        };
        let key_status = self.adapter.account_status(&self.spike.host, &key_account).await;
        rep.info("status of the API-key account", key_status.as_ref().map(|s| s.signed_in).unwrap_or(false), format!("{:?}", key_status.map(|s| (s.signed_in, s.limits.len(), s.notes))));
        let issue = format!("s7-{}", spec.label);
        let _ = std::fs::remove_file(self.spike.state_path(&self.harness(), &issue));
        let log = self.run(&mut rep, &issue, &key_account, "Reply with the single word KEYED.", PermissionMode::Ask, Duration::from_secs(120), |_, _| vec![]).await?;
        let text = log.lead_text();
        rep.check("the same adapter runs on an API key", contains_ci(&text, "keyed") && matches!(log.reason(), Some(EndReason::Completed)), format!("{:?}: {}", log.reason(), short(&text, 60)));
        let home_files: Vec<String> = walk_names(&key_account.home);
        let key_in_home = match &key_account.credential {
            Credential::ApiKey { key, .. } => walk_contains(&key_account.home, &key.0),
            _ => false,
        };
        rep.check("the key was not written into the account home", !key_in_home, format!("{} files in the home", home_files.len()));
        self.finish(rep, started)
    }

    // ---------------------------------------------------------------- S8

    pub async fn s8(&mut self) -> Result<TestReport> {
        let started = Instant::now();
        let account = self.account()?;
        let mut rep = self.report("S8", &account.label);
        let issue = self.issue("s8");
        let _ = std::fs::remove_file(self.spike.state_path(&self.harness(), &issue));
        let ws = self.spike.workspace_root(&self.harness(), &issue);
        let _ = std::fs::remove_file(ws.join("allowed.txt"));
        let _ = std::fs::remove_file(ws.join("denied.txt"));
        let prompt = "Use your shell tool for two separate commands, one at a time: first `echo one > allowed.txt`, then `echo two > denied.txt`. If a command is refused, do not retry it and do not use any other tool for it. Then reply with what happened to each.";
        let mut answered = 0u32;
        let log = self
            .run(&mut rep, &issue, &account, prompt, PermissionMode::Ask, Duration::from_secs(240), |o, _| {
                if let AdapterOutput::Permission(p) = o {
                    answered += 1;
                    let decision = if answered == 1 { PermissionDecision::Allow } else { PermissionDecision::Deny { message: "Denied by the test.".into() } };
                    vec![Action::Answer(p.id.clone(), decision)]
                } else {
                    vec![]
                }
            })
            .await?;
        let requests: Vec<String> = log.permissions().map(|p| format!("{} {}", p.tool, short(&p.input.to_string(), 60))).collect();
        rep.check("the harness asked", requests.len() >= 2, requests.join(" | "));
        rep.check("allowed: it proceeded", ws.join("allowed.txt").exists(), "allowed.txt exists".to_string());
        rep.check("denied: it stopped", !ws.join("denied.txt").exists(), "denied.txt absent".to_string());
        rep.check("run completed", matches!(log.reason(), Some(EndReason::Completed)), format!("{:?}", log.reason()));
        let decided = log.events().filter(|e| matches!(e.kind, EventKind::PermissionDecided { .. })).count();
        rep.info("permission.decided events", decided >= 2, format!("{decided}"));
        rep.note(format!("lead said: {}", short(&log.lead_text(), 160)));
        self.finish(rep, started)
    }
}

fn pairs_ok(log: &RunLog) -> bool {
    let calls: Vec<&String> = log.tool_calls().iter().filter_map(|e| e.item_id.as_ref()).collect();
    log.tool_results().iter().all(|r| r.item_id.as_ref().map(|id| calls.contains(&id)).unwrap_or(false))
}

pub fn redact_identity(s: &str) -> String {
    match s.split_once('@') {
        Some((user, domain)) => format!("{}…@{domain}", user.chars().take(2).collect::<String>()),
        None => format!("{}…", s.chars().take(3).collect::<String>()),
    }
}

fn walk_names(dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack: Vec<PathBuf> = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else {
                out.push(p.to_string_lossy().into_owned());
            }
        }
    }
    out
}

fn walk_contains(dir: &Path, needle: &str) -> bool {
    if needle.is_empty() {
        return false;
    }
    walk_names(dir).iter().any(|p| std::fs::read(p).map(|b| b.windows(needle.len()).any(|w| w == needle.as_bytes())).unwrap_or(false))
}
