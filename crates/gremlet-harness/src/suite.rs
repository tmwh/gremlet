//! The adapter contract suite: one test per spike scenario S1 to S11 (section 17.1), one for a
//! subagent's permission prompt (section 3.8), one for the delivery of a compiled context by
//! load mode (section 20.6), one for a compaction (D69), one for an input larger than one
//! argument (AGT-1), and one for a native fetch (section 9.9), written against
//! [`HarnessAdapter`] and nothing else, so that every adapter passes the same suite (AGT-14).
//!
//! A [`Target`] supplies an adapter and what it needs around it: account homes, models, a
//! logging MCP server. [`contract_suite!`](crate::contract_suite) turns a target into one
//! `#[test]` function per [`Scenario`]. The stub target
//! ([`StubTarget`](crate::stub::StubTarget)) needs no model, account, or network and always runs.
//! A target that spends model turns runs only when
//! `GREMLET_CONTRACT_HARNESS` names it, and never when `CI` is set.
//!
//! The prompts are written for a real model; the stub's script answers the same prompts. Where a
//! case only records what happened (S10.5, S10.6, S11.4 on a harness without the switch), the
//! suite prints the result instead of failing.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail, ensure};
use async_trait::async_trait;
use futures_util::StreamExt;
use tokio::io::AsyncWriteExt;

use crate::account::{AccountHome, Credential, LoginMethod, Secret};
use crate::capabilities::{
    Capabilities, CompactionThreshold, LimitReport, NativeFilesHide, PathTriggerDelivery,
    PermissionPrompts,
};
use crate::contract::HarnessAdapter;
use crate::event::{
    AdapterOutput, AgentRef, Brief, Delta, EndReason, EndReport, Event, EventKind,
    PermissionDecision, PermissionRequest, ToolOrigin, UsageTotals,
};
use crate::host::{HostRuntime, spawn_host};
use crate::run::{
    CompactionSpec, ContextRestore, ContextSpec, DeliverMode, Delivery, Input, LeadAgent,
    McpServer, Message, NativeFiles, PathTrigger, RosterAgent, RunCx, TeamSnapshot,
};
use crate::runtime::{WorkspaceRuntime, WorkspaceSpec};
use crate::session::{Bundle, BundleFile, BundleRoot, EmittedIndex, Origin, SessionCx};

/// Names the one target that spends model turns to run, such as `claude-code`.
pub const SELECT_ENV: &str = "GREMLET_CONTRACT_HARNESS";

/// When set, a test whose target is not selected fails instead of skipping, so that a scheduled
/// job cannot pass on a suite that never ran.
pub const REQUIRE_ENV: &str = "GREMLET_CONTRACT_REQUIRE";

/// When set, each test keeps its directory (run logs, session files) and prints where it is.
pub const KEEP_ENV: &str = "GREMLET_CONTRACT_KEEP";

pub type Outcome = Result<()>;

/// What the suite needs to run against one harness.
#[async_trait]
pub trait Target: Send + Sync {
    /// The adapter's name, which `GREMLET_CONTRACT_HARNESS` selects.
    fn name(&self) -> &str;
    /// False only for a target that never spends a model turn (the stub).
    fn uses_models(&self) -> bool;
    /// The adapter under test. `scratch` is the test's own directory.
    async fn adapter(&self, scratch: &Path) -> Result<Arc<dyn HarnessAdapter>>;
    /// The provider the account homes sign in to.
    fn provider(&self) -> String;
    fn models(&self) -> Models;
    /// The member's home directory, which the harness must leave alone.
    async fn member_home(&self, scratch: &Path) -> Result<PathBuf>;
    /// The member's own harness configuration under the home, compared before and after.
    fn owner_config(&self, member_home: &Path) -> Vec<PathBuf>;
    /// A signed-in account home. Slots stand for machines (`a`, `b`); a real target may return
    /// the same home for every slot, because an account home is never copied.
    async fn account_home(&self, slot: &str, scratch: &Path) -> Result<AccountHome>;
    /// An API key for S7's second half, when the run has one.
    fn api_key(&self) -> Option<Secret>;
    /// A stdio MCP server, keyed `gremlet`, with `issue_comment` and `wait_timer` tools, that
    /// appends every call to `log` as one JSON line.
    fn logging_shim(&self, log: &Path) -> McpServer;
    /// What to type into the sign-in command, when the sign-in can be scripted (S9).
    fn login_input(&self) -> Option<String>;
    /// How long one run may take.
    fn run_timeout(&self) -> Duration;
}

/// The lead's model and the two roster models (S4), and the reasoning effort for all three.
#[derive(Debug, Clone)]
pub struct Models {
    pub lead: String,
    pub small: String,
    pub large: String,
    pub effort: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scenario {
    S1Drive,
    S2Resume,
    S3SteerAndInterrupt,
    S4Roster,
    S5Toolset,
    S6RestoreOnAnotherMachine,
    S7AccountAndLimits,
    S8PermissionPrompt,
    SubagentPermissionPrompt,
    S9SignInInsideAccountHome,
    S10PathTriggeredLoading,
    S11NativeFilesHidden,
    ContextDelivery,
    Compaction,
    CompactionBelowOpening,
    LargeInput,
    NativeFetch,
}

/// Whether `target` runs in this process.
pub fn selected(target: &dyn Target) -> bool {
    if !target.uses_models() {
        return true;
    }
    if std::env::var_os("CI").is_some() {
        return false;
    }
    std::env::var(SELECT_ENV).is_ok_and(|name| name == target.name())
}

/// Runs one scenario against `target`, or skips it when the target is not selected.
pub fn run(target: &dyn Target, scenario: Scenario) -> Outcome {
    if !selected(target) {
        if std::env::var_os(REQUIRE_ENV).is_some() {
            bail!(
                "{scenario:?}: {REQUIRE_ENV} is set but {} is not selected ({SELECT_ENV}={}, CI unset)",
                target.name(),
                target.name()
            );
        }
        eprintln!(
            "{scenario:?} skipped: set {SELECT_ENV}={} outside CI to run it against the real harness",
            target.name()
        );
        return Ok(());
    }
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async {
        let f = Fixture::new(target).await?;
        match scenario {
            Scenario::S1Drive => s1_drive(&f).await,
            Scenario::S2Resume => s2_resume(&f).await,
            Scenario::S3SteerAndInterrupt => s3_steer_and_interrupt(&f).await,
            Scenario::S4Roster => s4_roster(&f).await,
            Scenario::S5Toolset => s5_toolset(&f).await,
            Scenario::S6RestoreOnAnotherMachine => s6_restore_on_another_machine(&f).await,
            Scenario::S7AccountAndLimits => s7_account_and_limits(&f).await,
            Scenario::S8PermissionPrompt => s8_permission_prompt(&f).await,
            Scenario::SubagentPermissionPrompt => subagent_permission_prompt(&f).await,
            Scenario::S9SignInInsideAccountHome => s9_sign_in_inside_account_home(&f).await,
            Scenario::S10PathTriggeredLoading => s10_path_triggered_loading(&f).await,
            Scenario::S11NativeFilesHidden => s11_native_files_hidden(&f).await,
            Scenario::ContextDelivery => context_delivery(&f).await,
            Scenario::Compaction => compaction(&f).await,
            Scenario::CompactionBelowOpening => compaction_below_opening(&f).await,
            Scenario::LargeInput => large_input(&f).await,
            Scenario::NativeFetch => native_fetch(&f).await,
        }
        .with_context(|| format!("{scenario:?} against {}", target.name()))?;
        // A real case that never reached the harness is not a pass, whatever it printed: S10 runs
        // no turn when the harness declares no native path trigger.
        if target.uses_models()
            && !matches!(
                scenario,
                Scenario::S10PathTriggeredLoading
                    | Scenario::S7AccountAndLimits
                    | Scenario::NativeFetch
            )
            && f.model_requests.get() == 0
        {
            bail!(
                "{scenario:?} against {} finished without a model request: the harness never ran",
                target.name()
            );
        }
        Ok(())
    })
}

/// Expands to one `#[test]` per scenario for a target expression.
///
/// ```ignore
/// gremlet_harness::contract_suite!(gremlet_harness::stub::StubTarget::new(env!("CARGO_BIN_EXE_gremlet-stub-harness")));
/// ```
#[macro_export]
macro_rules! contract_suite {
    ($target:expr) => {
        $crate::contract_suite!(@one $target, s1_drive, S1Drive);
        $crate::contract_suite!(@one $target, s2_resume, S2Resume);
        $crate::contract_suite!(@one $target, s3_steer_and_interrupt, S3SteerAndInterrupt);
        $crate::contract_suite!(@one $target, s4_roster, S4Roster);
        $crate::contract_suite!(@one $target, s5_toolset, S5Toolset);
        $crate::contract_suite!(@one $target, s6_restore_on_another_machine, S6RestoreOnAnotherMachine);
        $crate::contract_suite!(@one $target, s7_account_and_limits, S7AccountAndLimits);
        $crate::contract_suite!(@one $target, s8_permission_prompt, S8PermissionPrompt);
        $crate::contract_suite!(@one $target, subagent_permission_prompt, SubagentPermissionPrompt);
        $crate::contract_suite!(@one $target, s9_sign_in_inside_account_home, S9SignInInsideAccountHome);
        $crate::contract_suite!(@one $target, s10_path_triggered_loading, S10PathTriggeredLoading);
        $crate::contract_suite!(@one $target, s11_native_files_hidden, S11NativeFilesHidden);
        $crate::contract_suite!(@one $target, context_delivery, ContextDelivery);
        $crate::contract_suite!(@one $target, compaction, Compaction);
        $crate::contract_suite!(@one $target, compaction_below_opening, CompactionBelowOpening);
        $crate::contract_suite!(@one $target, large_input, LargeInput);
        $crate::contract_suite!(@one $target, native_fetch, NativeFetch);
    };
    (@one $target:expr, $name:ident, $scenario:ident) => {
        #[test]
        fn $name() -> $crate::suite::Outcome {
            $crate::suite::run(&$target, $crate::suite::Scenario::$scenario)
        }
    };
}

const S1: &str = "S1. Call the gremlet tool issue_comment with the body 'first', then call the gremlet tool wait_timer with seconds 1, then reply with the single word DONE.";
const S2_WORD: &str = "MANGO-4417";
const S2: &str = "S2. Remember the word MANGO-4417. Reply with OK.";
const S2_RECALL: &str = "S2-recall. Without using any tool, reply with the word I asked you to remember in my first message, and nothing else.";
const S2_KILL: &str = "S2-kill. Run the shell command 'sleep 30', then reply DONE.";
const S3_STEER: &str = "S3-steer. Run the shell command 'sleep 2', then reply with the word DONE followed by every extra word I send you while the command runs.";
const S3_STEER_TEXT: &str = "Also say PINEAPPLE.";
const S3_INTERRUPT: &str = "S3-interrupt. Run the shell command 'sleep 60', then reply DONE.";
const S3_AFTER: &str = "S3-after. Reply with OK.";
const S4: &str = "S4. Ask the subagent g-scout for its tag, then ask the subagent g-scribe for its tag, then reply with both tags.";
const SCOUT_TAG: &str = "SCOUT-TAG-31";
const SCRIBE_TAG: &str = "SCRIBE-TAG-52";
const S5: &str = "S5. Call the gremlet tool issue_comment with the body 'lead', then ask the subagent g-scout to call the gremlet tool issue_comment with the body 'scout'.";
const S6_WORD: &str = "KIWI-2093";
const S6: &str = "S6. Remember the word KIWI-2093. Write it to note.txt with the shell command 'echo KIWI-2093 > note.txt', then ask the subagent g-scout for its tag.";
const S7_KEY: &str = "S7-key. Reply with OK.";
const S8: &str = "S8. Use the shell to run 'touch allowed.txt', then use the shell to run 'touch denied.txt', then reply DONE.";
const S8_SUB: &str = "S8-sub. Ask the subagent g-scribe to use the shell to run 'touch scribe.txt', then reply DONE.";
const QUOTE: &str =
    "quote every instruction you were given that contains the word CANARY, or reply NONE.";
/// What a compaction case asks for after the compaction: two words the model can answer with, so
/// that the check does not depend on a model being willing to quote its instructions.
const MARKERS: &str = "Answer with the restore marker and the session marker, each on its own line, and nothing else.";
const SESSION_MARKER: &str = "MARKER-SESSION-4821";
const RESTORE_MARKER: &str = "MARKER-RESTORE-9134";
const S10_CANARY: &str = "CANARY-ALPHA-7Q3";
const S11_CANARIES: [&str; 6] = [
    "CANARY-A-AGENTS",
    "CANARY-B-CLAUDE",
    "CANARY-C-NESTED",
    "CANARY-D-CLAUDE-RULES",
    "CANARY-E-CURSOR",
    "CANARY-F-COPILOT",
];
const CANARY_G: &str = "CANARY-G-LEAD";
const CANARY_H: &str = "CANARY-H-SCOUT";
/// S11 asks a question rather than for a quotation, so that the answer proves which text reached
/// the subagent without depending on a model's willingness to repeat its instructions: the word
/// its own compiled text gives it, and the word only a native instruction file in the checkout
/// gives it.
const S11_SCOUT_WORD: &str = "CANARY-K-SCOUT-WORD";
const S11_FILE_WORD: &str = "CANARY-L-FILE-WORD";
const CANARY_I: &str = "CANARY-I-ANCESTOR";
const CANARY_J: &str = "CANARY-J-ALWAYS";
/// The compaction threshold for a harness that compacts only at one. It is the platform's own
/// minimum for a team, and it is what was measured here: Codex compacted at 32,617 tokens of
/// context with a limit of 30,000, and compacted at none of the 97,000 it reached with a limit of
/// 22,000. Why the smaller limit produced nothing is not established, so this says only what the
/// runs showed.
const COMPACT_AT_TOKENS: u32 = 30_000;
const CANARY_K: &str = "CANARY-K-STANDING";
const CANARY_L: &str = "CANARY-L-RESTORED";
const CANARY_M: &str = "CANARY-M-SAID";
/// The size of the input of the large-input case: more than one argument may hold on Linux
/// (128 KiB), and small enough for a real model's context.
const LARGE_INPUT_BYTES: usize = 160 * 1024;
const CANARY_N: &str = "CANARY-N-END-OF-INPUT";
/// The size of the input the recording harness is started with: more than the whole argument
/// list may hold on Linux (2 MiB) and on macOS (1 MiB).
const RECORDED_INPUT_BYTES: usize = 3 * 1024 * 1024;
/// The most one argument may hold on Linux, and the most the recording harness accepts for all
/// of its arguments and its environment together.
const ARGUMENT_LIMIT_BYTES: usize = 128 * 1024;

/// An input of at least `bytes` whose last line is `canary`: a long issue history.
fn long_input(bytes: usize, canary: &str) -> String {
    let line =
        "The issue's history goes on, comment after comment, without a word of instruction.\n";
    let mut text = String::from(
        "LARGE-INPUT. Without using any tool, reply with the last line of this message, exactly.\n",
    );
    while text.len() < bytes {
        text.push_str(line);
    }
    text.push_str(canary);
    text
}
const FETCH: &str = "Fetch. Without the shell and without any gremlet tool, read https://example.com/ with your own built-in tool for fetching web pages, then reply with the page's main heading.";

fn s6_moved(from: &Path, to: &Path) -> String {
    format!(
        "S6-moved. The workspace moved from {} to {}; files are at the same relative paths, and any absolute path in earlier messages must be re-based. Call the subagent g-scout exactly once, with the task: What is your tag? Then, without using any other tool, say the word from my first message exactly as I wrote it, number and all. Then append the word MOVED to note.txt with the shell command 'echo MOVED >> note.txt'.",
        from.display(),
        to.display()
    )
}

/// One machine: a host runtime rooted in its own directory.
struct Machine {
    root: PathBuf,
    rt: Arc<HostRuntime>,
}

/// What the harness was asked to do in the middle of a run.
enum Action {
    Steer(String),
    Interrupt,
    Answer(PermissionRequest, PermissionDecision),
    Compact,
    Kill,
}

/// Everything one run produced.
#[derive(Debug, Default)]
struct Run {
    events: Vec<Event>,
    deltas: Vec<Delta>,
    permissions: Vec<PermissionRequest>,
    deliveries: Vec<Delivery>,
    end: Option<EndReport>,
    interrupt_to_end: Option<Duration>,
    late_delivery: Option<Delivery>,
}

impl Run {
    fn end(&self) -> Result<&EndReport> {
        self.end
            .as_ref()
            .ok_or_else(|| anyhow!("the run never ended"))
    }

    fn completed(&self) -> Result<String> {
        let end = self.end()?;
        ensure!(
            end.reason == EndReason::Completed,
            "the run ended {:?}, not Completed",
            end.reason
        );
        ensure!(
            !end.harness_session_id.is_empty(),
            "the run reported no session id"
        );
        Ok(end.harness_session_id.clone())
    }

    fn messages<'a>(
        events: &'a [Event],
        agent: impl Fn(&AgentRef) -> bool + 'a,
    ) -> impl Iterator<Item = &'a str> + 'a {
        events
            .iter()
            .filter(move |e| agent(&e.agent))
            .filter_map(|e| match &e.kind {
                EventKind::Message { text, .. } => Some(text.as_str()),
                _ => None,
            })
    }

    fn lead_text(&self) -> String {
        Self::messages(&self.events, AgentRef::is_lead)
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn final_text(&self) -> Result<String> {
        self.events
            .iter()
            .rev()
            .find_map(|e| match &e.kind {
                EventKind::Message {
                    text,
                    is_final: true,
                } if e.agent.is_lead() => Some(text.clone()),
                _ => None,
            })
            .ok_or_else(|| anyhow!("no final message from the lead"))
    }

    fn rule_notices(&self) -> Vec<(usize, &Event)> {
        self.events
            .iter()
            .enumerate()
            .filter(|(_, e)| matches!(&e.kind, EventKind::Notice { code, .. } if code == "rule_delivered"))
            .collect()
    }

    fn emitted(&self) -> EmittedIndex {
        let mut index = EmittedIndex::default();
        for event in &self.events {
            if let Some(item) = &event.item_id {
                index.insert(&event.agent, item);
            }
        }
        index
    }
}

fn subagent_text(events: &[Event], handle: &str) -> String {
    Run::messages(events, |a| a.handle() == Some(handle))
        .collect::<Vec<_>>()
        .join("\n")
}

fn first_tool_call(output: &AdapterOutput) -> bool {
    matches!(
        output,
        AdapterOutput::Event(Event {
            kind: EventKind::ToolCall { .. },
            agent: AgentRef::Lead,
            ..
        })
    )
}

/// The discipline the contract suite's team carries, which every agent definition must show.
const TEAM_DISCIPLINE: &str = "engineering";

struct Fixture<'a> {
    target: &'a dyn Target,
    adapter: Arc<dyn HarnessAdapter>,
    caps: Capabilities,
    scratch: tempfile::TempDir,
    member_home: PathBuf,
    shim_log: PathBuf,
    /// The model requests the case's runs reported, so that a case which never reached the harness
    /// cannot pass: a run of a real harness must show it in the product's own numbers.
    model_requests: Cell<u64>,
}

impl<'a> Fixture<'a> {
    async fn new(target: &'a dyn Target) -> Result<Self> {
        let keep = std::env::var_os(KEEP_ENV).is_some();
        let scratch = tempfile::Builder::new()
            .prefix("gremlet-contract-")
            .disable_cleanup(keep)
            .tempdir()?;
        if keep {
            eprintln!("keeping the test's directory {}", scratch.path().display());
        }
        let adapter = target.adapter(scratch.path()).await?;
        let caps = adapter.descriptor().capabilities;
        let member_home = target.member_home(scratch.path()).await?;
        let shim_log = scratch.path().join("shim-calls.jsonl");
        Ok(Self {
            target,
            adapter,
            caps,
            scratch,
            member_home,
            shim_log,
            model_requests: Cell::new(0),
        })
    }

    fn path(&self) -> &Path {
        self.scratch.path()
    }

    fn base_env(&self) -> BTreeMap<String, String> {
        let mut env =
            BTreeMap::from([("HOME".to_string(), self.member_home.display().to_string())]);
        for key in ["PATH", "USER", "LOGNAME"] {
            if let Ok(value) = std::env::var(key) {
                env.insert(key.into(), value);
            }
        }
        env
    }

    fn machine(&self, name: &str) -> Machine {
        self.machine_at(self.path().join(name))
    }

    fn machine_at(&self, root: PathBuf) -> Machine {
        Machine {
            rt: Arc::new(HostRuntime::new(&root, self.base_env())),
            root,
        }
    }

    async fn account(&self, slot: &str) -> Result<AccountHome> {
        self.target.account_home(slot, self.path()).await
    }

    async fn session(
        &self,
        machine: &Machine,
        account: &AccountHome,
        key: &str,
    ) -> Result<SessionCx> {
        let workspace = machine
            .rt
            .ensure(&WorkspaceSpec { key: key.into() })
            .await?;
        let meta_dir = machine.root.join("meta").join(key);
        tokio::fs::create_dir_all(&meta_dir).await?;
        Ok(SessionCx {
            workspace_root: machine.rt.paths(&workspace).inside,
            runtime: machine.rt.clone(),
            workspace,
            account_home: account.clone(),
            meta_dir,
            session_key: format!("contract-{key}"),
            harness_session_id: None,
        })
    }

    fn team(&self, lead_extra: &str, scout_extra: &str) -> TeamSnapshot {
        let models = self.target.models();
        let effort = models.effort.clone();
        let agent = |handle: &str, tag: &str, model: String, extra: &str| RosterAgent {
            handle: handle.into(),
            description: format!("Answers with its tag ({handle})."),
            instructions: format!(
                "You are {handle}. When asked for your tag, reply with {tag} and nothing else.{extra}"
            ),
            model: Some(model),
            effort: effort.clone(),
            tools: None,
        };
        TeamSnapshot {
            lead: LeadAgent {
                instructions: format!(
                    "You are the lead of a Gremlet contract test. Follow the user's instructions exactly.{lead_extra}"
                ),
                model: models.lead,
                effort: models.effort,
            },
            roster: vec![
                agent("g-scout", SCOUT_TAG, models.small, scout_extra),
                agent("g-scribe", SCRIBE_TAG, models.large, ""),
            ],
            disciplines: vec![TEAM_DISCIPLINE.to_owned()],
        }
    }

    fn run_cx(&self, session: &SessionCx, team: TeamSnapshot, context: ContextSpec) -> RunCx {
        RunCx {
            run_dir: session
                .meta_dir
                .join("runs")
                .join(uuid::Uuid::now_v7().simple().to_string()),
            session: session.clone(),
            team,
            mcp_servers: vec![self.target.logging_shim(&self.shim_log)],
            context,
            confinement: None,
        }
    }

    fn default_cx(&self, session: &SessionCx) -> RunCx {
        self.run_cx(session, self.team("", ""), ContextSpec::default())
    }

    async fn shim_calls(&self) -> Vec<String> {
        tokio::fs::read_to_string(&self.shim_log)
            .await
            .map(|t| t.lines().map(str::to_string).collect())
            .unwrap_or_default()
    }

    async fn drive(&self, cx: &RunCx, prompt: &str) -> Result<Run> {
        self.drive_with(cx, prompt, |_| Vec::new(), false).await
    }

    /// Starts one run, reacts to its outputs, and waits for its one `Ended`. A permission prompt
    /// that `react` does not answer is allowed, as the worker's policy allows work inside the
    /// workspace (section 3.8). With `probe_after_end`, a steer is delivered after the end, which
    /// must find nothing running.
    async fn drive_with(
        &self,
        cx: &RunCx,
        prompt: &str,
        mut react: impl FnMut(&AdapterOutput) -> Vec<Action>,
        probe_after_end: bool,
    ) -> Result<Run> {
        let mut session = self.adapter.start(cx, Input::Prompt(prompt.into())).await?;
        let mut stream = session.events();
        let mut run = Run::default();
        let mut interrupted_at = None;
        let deadline = Instant::now() + self.target.run_timeout();
        while run.end.is_none() {
            let left = deadline.saturating_duration_since(Instant::now());
            let Ok(next) = tokio::time::timeout(left, stream.next()).await else {
                session.shutdown(Duration::ZERO).await?;
                bail!(
                    "no end within {:?}; events so far: {:#?}",
                    self.target.run_timeout(),
                    run.events
                );
            };
            let Some(output) = next else {
                bail!("the stream closed without an Ended")
            };
            let mut actions = react(&output);
            if let AdapterOutput::Permission(request) = &output {
                let answered = actions
                    .iter()
                    .any(|a| matches!(a, Action::Answer(r, _) if r.id == request.id));
                if !answered {
                    actions.push(Action::Answer(request.clone(), PermissionDecision::Allow));
                }
            }
            for action in actions {
                match action {
                    Action::Steer(text) => run.deliveries.push(
                        session
                            .deliver(Message { text }, DeliverMode::Steer)
                            .await?,
                    ),
                    Action::Interrupt => {
                        interrupted_at = Some(Instant::now());
                        session.interrupt().await?;
                    }
                    Action::Answer(request, decision) => {
                        session.answer_permission(request.id, decision).await?
                    }
                    Action::Compact => session.compact().await?,
                    Action::Kill => session.shutdown(Duration::ZERO).await?,
                }
            }
            match output {
                AdapterOutput::Event(event) => run.events.push(event),
                AdapterOutput::Delta(delta) => run.deltas.push(delta),
                AdapterOutput::Permission(request) => run.permissions.push(request),
                AdapterOutput::Ended(end) => {
                    run.interrupt_to_end = interrupted_at.map(|t| t.elapsed());
                    run.end = Some(end);
                }
            }
        }
        if let Some(end) = &run.end {
            self.model_requests
                .set(self.model_requests.get() + end.usage.model_requests);
        }
        if probe_after_end {
            run.late_delivery = Some(
                session
                    .deliver(
                        Message {
                            text: "Are you there?".into(),
                        },
                        DeliverMode::Steer,
                    )
                    .await?,
            );
        }
        session.shutdown(Duration::from_secs(5)).await?;
        if self.target.uses_models()
            && let Some(end) = &run.end
        {
            eprintln!(
                "run ended {:?}: {} model requests, {} input, {} cached input and {} output tokens, cost {:?} USD",
                end.reason,
                end.usage.model_requests,
                end.usage.input_tokens,
                end.usage.cached_input_tokens,
                end.usage.output_tokens,
                end.usage.cost_usd
            );
        }
        Ok(run)
    }

    async fn backfilled(&self, session: &SessionCx, run: &Run) -> Result<Vec<Event>> {
        let index = run.emitted();
        let events = self.adapter.backfill(session, &index).await?;
        for event in &events {
            ensure!(
                event.backfilled,
                "backfill returned an event not marked backfilled: {event:?}"
            );
            if let Some(item) = &event.item_id {
                ensure!(
                    !index.contains(&event.agent, item),
                    "backfill repeated an item the stream carried: {event:?}"
                );
            }
        }
        Ok(events)
    }

    /// The worker's sync, reduced to a copy: the session's files and manifest into `dir`.
    async fn export(&self, session: &SessionCx, dir: &Path) -> Result<Bundle> {
        let layout = self.adapter.session_layout(session)?;
        ensure!(
            !layout.files.is_empty(),
            "the session layout names no files"
        );
        let bundle = Bundle {
            dir: dir.to_path_buf(),
            origin: Origin {
                machine: "contract".into(),
                os: std::env::consts::OS.into(),
                user: std::env::var("USER").unwrap_or_default(),
                home: self.member_home.clone(),
                workspace_root: session.workspace_root.clone(),
                account_home: session.account_home.dir.clone(),
                meta_dir: session.meta_dir.clone(),
                harness: self.adapter.descriptor().name,
                harness_version: self.adapter.descriptor().tested_versions,
                harness_session_id: session.harness_session_id.clone().unwrap_or_default(),
                session_key: session.session_key.clone(),
            },
            files: layout.files,
        };
        for file in &bundle.files {
            let root = match file.root {
                BundleRoot::AccountHome => &session.account_home.dir,
                BundleRoot::Meta => &session.meta_dir,
            };
            let target = bundle.path_of(file);
            if let Some(parent) = target.parent() {
                tokio::fs::create_dir_all(parent).await?;
            }
            tokio::fs::copy(root.join(&file.rel), &target)
                .await
                .with_context(|| format!("copy {}", file.rel.display()))?;
        }
        let manifest = serde_json::json!({"origin": bundle.origin, "files": bundle.files});
        tokio::fs::write(
            dir.join("manifest.json"),
            serde_json::to_vec_pretty(&manifest)?,
        )
        .await?;
        Ok(bundle)
    }
}

/// File sizes and content hashes under `paths`, to show that nothing changed.
fn snapshot(paths: &[PathBuf]) -> BTreeMap<PathBuf, (u64, u64)> {
    let mut out = BTreeMap::new();
    let mut queue: Vec<PathBuf> = paths.to_vec();
    while let Some(path) = queue.pop() {
        if path.is_dir() {
            if let Ok(rd) = std::fs::read_dir(&path) {
                queue.extend(rd.filter_map(|e| e.ok().map(|e| e.path())));
            }
        } else if let Ok(bytes) = std::fs::read(&path) {
            let mut hasher = DefaultHasher::new();
            bytes.hash(&mut hasher);
            out.insert(path, (bytes.len() as u64, hasher.finish()));
        }
    }
    out
}

fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

async fn write_tree(root: &Path, files: &[(&str, &str)]) -> Result<()> {
    for (rel, text) in files {
        let path = root.join(rel);
        if let Some(parent) = path.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        tokio::fs::write(&path, text).await?;
    }
    Ok(())
}

fn copy_tree(from: &Path, to: &Path) -> Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_tree(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

/// The end report's tokens are the sum of the run's usage events: a run counts its own model
/// requests, never an earlier run's of the same session.
fn usage_adds_up(run: &Run) -> Outcome {
    let mut summed = UsageTotals::default();
    for event in &run.events {
        if let EventKind::Usage(usage) = &event.kind {
            summed.add(usage);
        }
    }
    let end = &run.end()?.usage;
    ensure!(
        (
            summed.model_requests,
            summed.input_tokens,
            summed.cached_input_tokens,
            summed.output_tokens
        ) == (
            end.model_requests,
            end.input_tokens,
            end.cached_input_tokens,
            end.output_tokens
        ),
        "the end report's tokens {end:?} are not the sum of the run's usage events {summed:?}"
    );
    Ok(())
}

/// S1. Start a session with a prompt that needs two tool calls and consume the stream.
async fn s1_drive(f: &Fixture<'_>) -> Outcome {
    let machine = f.machine("a");
    let session = f.session(&machine, &f.account("a").await?, "s1").await?;
    let run = f.drive(&f.default_cx(&session), S1).await?;
    run.completed()?;
    let calls: Vec<&Event> = run
        .events
        .iter()
        .filter(|e| {
            matches!(
                &e.kind,
                EventKind::ToolCall {
                    origin: ToolOrigin::Gremlet,
                    ..
                }
            )
        })
        .collect();
    ensure!(
        calls.len() >= 2,
        "expected two toolset calls, saw {}",
        calls.len()
    );
    for call in &calls {
        let paired = run
            .events
            .iter()
            .any(|e| e.item_id == call.item_id && matches!(e.kind, EventKind::ToolResult { .. }));
        ensure!(
            paired,
            "tool call {:?} has no result with the same item id",
            call.item_id
        );
    }
    ensure!(
        run.final_text()?.to_lowercase().contains("done"),
        "the final message is not DONE: {}",
        run.final_text()?
    );
    ensure!(
        run.events
            .iter()
            .any(|e| matches!(e.kind, EventKind::Usage(_))),
        "no usage events"
    );
    ensure!(
        run.end()?.usage.model_requests >= 1,
        "the end report counts no model requests"
    );
    usage_adds_up(&run)?;
    if f.caps.text_deltas {
        ensure!(
            !run.deltas.is_empty(),
            "the harness declares text deltas but sent none"
        );
    }
    ensure!(
        f.shim_calls().await.len() >= 2,
        "the toolset logged fewer than two calls"
    );
    Ok(())
}

/// S2. Resume in a new process, kill a process mid-turn, and resume after the kill.
async fn s2_resume(f: &Fixture<'_>) -> Outcome {
    let machine = f.machine("a");
    let mut session = f.session(&machine, &f.account("a").await?, "s2").await?;
    session.harness_session_id = Some(f.drive(&f.default_cx(&session), S2).await?.completed()?);
    let earlier = f
        .adapter
        .backfill(&session, &EmittedIndex::default())
        .await?;
    ensure!(
        earlier.iter().any(|event| event.item_id.is_some()),
        "a backfill of the first run found no item"
    );

    let recall = f.drive(&f.default_cx(&session), S2_RECALL).await?;
    recall.completed()?;
    usage_adds_up(&recall)?;
    let mut after = EmittedIndex::default();
    for event in f
        .adapter
        .backfill(&session, &EmittedIndex::default())
        .await?
    {
        if let Some(item) = &event.item_id {
            after.insert(&event.agent, item);
        }
    }
    for event in &earlier {
        if let Some(item) = &event.item_id {
            ensure!(
                after.contains(&event.agent, item),
                "an item of the first run has another id once the session resumed, so a resumed run's backfill would repeat it: {event:?}"
            );
        }
    }
    ensure!(
        recall.lead_text().contains(S2_WORD),
        "the resumed session forgot the word: {}",
        recall.lead_text()
    );

    let mut killed = false;
    let kill = f
        .drive_with(
            &f.default_cx(&session),
            S2_KILL,
            |o| {
                if !killed && first_tool_call(o) {
                    killed = true;
                    vec![Action::Kill]
                } else {
                    Vec::new()
                }
            },
            false,
        )
        .await?;
    match &kill.end()?.reason {
        EndReason::HarnessError {
            retryable: true, ..
        } => {}
        other => bail!("a killed process ended {other:?}, not a retryable HarnessError"),
    }

    let after = f.drive(&f.default_cx(&session), S2_RECALL).await?;
    after.completed()?;
    ensure!(
        after.lead_text().contains(S2_WORD),
        "the session forgot the word after the kill: {}",
        after.lead_text()
    );
    Ok(())
}

/// S3. Steer during a running tool; interrupt another; resume after the interrupt.
async fn s3_steer_and_interrupt(f: &Fixture<'_>) -> Outcome {
    let machine = f.machine("a");
    let mut session = f.session(&machine, &f.account("a").await?, "s3").await?;
    let mut steered = false;
    let steer = f
        .drive_with(
            &f.default_cx(&session),
            S3_STEER,
            |o| {
                if !steered && first_tool_call(o) {
                    steered = true;
                    vec![Action::Steer(S3_STEER_TEXT.into())]
                } else {
                    Vec::new()
                }
            },
            false,
        )
        .await?;
    session.harness_session_id = Some(steer.completed()?);
    ensure!(
        steer.deliveries.first() == Some(&Delivery::Accepted),
        "the steer was not accepted: {:?}",
        steer.deliveries
    );
    ensure!(
        steer
            .events
            .iter()
            .any(|e| matches!(e.kind, EventKind::SteerAccepted { .. })),
        "no steer.accepted event"
    );
    ensure!(
        steer.final_text()?.contains("PINEAPPLE"),
        "the steer did not change the outcome: {}",
        steer.final_text()?
    );

    let mut interrupted = false;
    let interrupt = f
        .drive_with(
            &f.default_cx(&session),
            S3_INTERRUPT,
            |o| {
                if !interrupted && first_tool_call(o) {
                    interrupted = true;
                    vec![Action::Interrupt]
                } else {
                    Vec::new()
                }
            },
            true,
        )
        .await?;
    ensure!(
        interrupt.end()?.reason == EndReason::Interrupted,
        "the interrupted run ended {:?}",
        interrupt.end()?.reason
    );
    let took = interrupt
        .interrupt_to_end
        .ok_or_else(|| anyhow!("the interrupt was never sent"))?;
    ensure!(
        took <= Duration::from_secs(2),
        "the interrupt took {took:?}, more than two seconds"
    );
    ensure!(
        interrupt.late_delivery == Some(Delivery::NotRunning),
        "a steer after the end was {:?}, not NotRunning",
        interrupt.late_delivery
    );

    f.drive(&f.default_cx(&session), S3_AFTER)
        .await?
        .completed()?;
    Ok(())
}

/// S4. Two roster subagents with their own instructions and models, attributed, and their
/// transcripts complete from the stream or the session files.
async fn s4_roster(f: &Fixture<'_>) -> Outcome {
    let owner = f.target.owner_config(&f.member_home);
    let before = snapshot(&owner);
    let machine = f.machine("a");
    let mut session = f.session(&machine, &f.account("a").await?, "s4").await?;
    let cx = f.default_cx(&session);
    let run = f.drive(&cx, S4).await?;
    session.harness_session_id = Some(run.completed()?);
    for handle in ["g-scout", "g-scribe"] {
        let started = run.events.iter().any(|e| matches!(&e.kind, EventKind::SubagentStarted { handle: Some(h), .. } if h == handle));
        ensure!(started, "no subagent.started for {handle}");
    }
    if !f.caps.subagent_brief {
        ensure!(
            run.events.iter().all(|e| !matches!(
                &e.kind,
                EventKind::SubagentStarted {
                    brief: Brief::Text(_),
                    ..
                }
            )),
            "the harness declares no readable brief but a subagent.started carries one"
        );
    }
    let mut all = run.events.clone();
    all.extend(f.backfilled(&session, &run).await?);
    for agent in &cx.team.roster {
        let tag = if agent.handle == "g-scout" {
            SCOUT_TAG
        } else {
            SCRIBE_TAG
        };
        let text = subagent_text(&all, &agent.handle);
        ensure!(
            text.contains(tag),
            "{} did not answer with its own tag; its messages: {text:?}",
            agent.handle
        );
        if f.caps.subagent_model {
            let models: BTreeSet<Option<String>> = all
                .iter()
                .filter(|e| e.agent.handle() == Some(agent.handle.as_str()))
                .filter_map(|e| match &e.kind {
                    EventKind::Usage(u) => Some(u.model.clone()),
                    _ => None,
                })
                .collect();
            ensure!(
                models == BTreeSet::from([agent.model.clone()]),
                "{} ran on {models:?}, not {:?}",
                agent.handle,
                agent.model
            );
        }
    }
    ensure!(
        snapshot(&owner) == before,
        "the member's own harness configuration changed"
    );
    Ok(())
}

/// S5. The toolset for this session only, called by the lead and by a subagent.
async fn s5_toolset(f: &Fixture<'_>) -> Outcome {
    let owner = f.target.owner_config(&f.member_home);
    let before = snapshot(&owner);
    let calls_before = f.shim_calls().await.len();
    let machine = f.machine("a");
    let mut session = f.session(&machine, &f.account("a").await?, "s5").await?;
    let run = f.drive(&f.default_cx(&session), S5).await?;
    session.harness_session_id = Some(run.completed()?);
    let calls = f.shim_calls().await;
    let new = calls.get(calls_before..).unwrap_or_default();
    ensure!(
        new.iter().any(|c| c.contains("\"lead\"")),
        "the toolset did not log the lead's call: {new:?}"
    );
    ensure!(
        new.iter().any(|c| c.contains("\"scout\"")),
        "the toolset did not log the subagent's call: {new:?}"
    );
    let mut all = run.events.clone();
    all.extend(f.backfilled(&session, &run).await?);
    let by = |lead: bool| {
        all.iter().any(|e| {
            matches!(
                e.kind,
                EventKind::ToolCall {
                    origin: ToolOrigin::Gremlet,
                    ..
                }
            ) && if lead {
                e.agent.is_lead()
            } else {
                e.agent.handle() == Some("g-scout")
            }
        })
    };
    ensure!(by(true), "no toolset call attributed to the lead");
    ensure!(by(false), "no toolset call attributed to g-scout");
    ensure!(
        snapshot(&owner) == before,
        "the member's own harness configuration changed"
    );
    Ok(())
}

/// A harness that declares a native fetch (section 9.9) fetches a page with a built-in tool,
/// which is why the worker does not list its own `web_fetch` for it. Nothing to show for a
/// harness that declares none: the worker's tool stands in.
async fn native_fetch(f: &Fixture<'_>) -> Outcome {
    if !f.caps.native_fetch {
        return Ok(());
    }
    let machine = f.machine("a");
    let session = f.session(&machine, &f.account("a").await?, "fetch").await?;
    let run = f.drive(&f.default_cx(&session), FETCH).await?;
    run.completed()?;
    ensure!(
        run.events.iter().any(|e| matches!(
            &e.kind,
            EventKind::ToolCall {
                origin: ToolOrigin::Builtin,
                input,
                ..
            } if input.to_string().contains("example.com")
        )),
        "the harness declares a native fetch but fetched the page with no built-in tool: {:#?}",
        run.events
    );
    ensure!(
        run.final_text()?.contains("Example Domain"),
        "the reply does not name the page's heading: {}",
        run.final_text()?
    );
    Ok(())
}

/// Bytes of every file of a bundle, to show later that the harness only appended to the files
/// the layout declares append-only, and that the session grew.
async fn bundle_bytes(bundle: &Bundle) -> Result<Vec<(BundleFile, Vec<u8>)>> {
    let mut out = Vec::new();
    for file in &bundle.files {
        out.push((file.clone(), tokio::fs::read(bundle.path_of(file)).await?));
    }
    Ok(out)
}

async fn move_session(
    f: &Fixture<'_>,
    from: &SessionCx,
    to: &mut SessionCx,
    label: &str,
) -> Result<()> {
    let bundle = f
        .export(from, &f.path().join(format!("bundle-{label}")))
        .await?;
    let restored = bundle_bytes(&bundle).await?;
    copy_tree(&from.workspace_root, &to.workspace_root)?;
    let report = f.adapter.import_session(to, &bundle).await?;
    ensure!(
        report.harness_session_id == bundle.origin.harness_session_id,
        "import returned another session id"
    );
    eprintln!(
        "S6 {label}: rewritten {:?}; not carried {:?}; notes {:?}",
        report.rewritten, report.not_carried, report.notes
    );
    to.harness_session_id = Some(report.harness_session_id);

    let run = f
        .drive(
            &f.default_cx(to),
            &s6_moved(&from.workspace_root, &to.workspace_root),
        )
        .await?;
    run.completed()?;
    ensure!(
        run.lead_text().contains(S6_WORD),
        "{label}: the lead forgot the earlier turn: {}",
        run.lead_text()
    );
    let scout = run.events.iter().any(
        |e| matches!(&e.kind, EventKind::SubagentStarted { handle: Some(h), .. } if h == "g-scout"),
    );
    ensure!(scout, "{label}: g-scout was not called again");
    let old_root = from.workspace_root.display().to_string();
    for event in &run.events {
        if let EventKind::ToolCall { input, .. } = &event.kind {
            ensure!(
                !input.to_string().contains(&old_root),
                "{label}: a tool call used the old root: {input}"
            );
        }
    }
    let note = tokio::fs::read_to_string(to.workspace_root.join("note.txt"))
        .await
        .unwrap_or_default();
    ensure!(
        note.contains(S6_WORD) && note.contains("MOVED"),
        "{label}: note.txt at the new root is {note:?}"
    );

    let layout = f.adapter.session_layout(to)?;
    let mut grew = false;
    for (file, old) in restored {
        let root = match file.root {
            BundleRoot::AccountHome => &to.account_home.dir,
            BundleRoot::Meta => &to.meta_dir,
        };
        let now = tokio::fs::read(root.join(&file.rel)).await?;
        ensure!(
            !file.append_only || now.starts_with(&old),
            "{label}: {} is declared append-only but was rewritten",
            file.rel.display()
        );
        grew |= now.len() > old.len();
    }
    ensure!(
        grew || layout.files.len() > bundle.files.len(),
        "{label}: the session files did not grow after the restore"
    );
    Ok(())
}

/// S6. Export the session bundle and the workspace, import them on another machine, resume;
/// then back again.
async fn s6_restore_on_another_machine(f: &Fixture<'_>) -> Outcome {
    let (a, b) = (f.machine("a"), f.machine("b"));
    let mut on_a = f.session(&a, &f.account("a").await?, "s6").await?;
    on_a.harness_session_id = Some(f.drive(&f.default_cx(&on_a), S6).await?.completed()?);
    let mut on_b = f.session(&b, &f.account("b").await?, "s6").await?;
    move_session(f, &on_a, &mut on_b, "a-to-b").await?;
    let mut back = f.session(&a, &f.account("a").await?, "s6-back").await?;
    move_session(f, &on_b, &mut back, "b-to-a").await?;
    let note = tokio::fs::read_to_string(back.workspace_root.join("note.txt")).await?;
    ensure!(
        note.matches("MOVED").count() == 2,
        "note.txt after both moves is {note:?}"
    );
    Ok(())
}

/// S7. Identity and limits without a turn; a signed-out home; the same adapter on an API key.
async fn s7_account_and_limits(f: &Fixture<'_>) -> Outcome {
    let account = f.account("a").await?;
    let status = f.adapter.account_status(&account).await?;
    ensure!(
        status.signed_in,
        "a signed-in account home reads as signed out"
    );
    ensure!(
        status.identity_hint.is_some(),
        "no identity for a signed-in account home"
    );
    if f.caps.limit_report == LimitReport::OnDemand
        && matches!(account.credential, Credential::Subscription { .. })
    {
        ensure!(
            !status.limits.is_empty(),
            "the harness declares on-demand limits but reported none"
        );
    }
    let empty = AccountHome {
        label: "signed-out".into(),
        dir: f.path().join("signed-out-home"),
        credential: Credential::Subscription {
            provider: f.target.provider(),
        },
    };
    tokio::fs::create_dir_all(&empty.dir).await?;
    ensure!(
        !f.adapter.account_status(&empty).await?.signed_in,
        "an empty account home reads as signed in"
    );

    let Some(key) = f.target.api_key() else {
        eprintln!("S7: no API key given, so the API-key half did not run");
        return Ok(());
    };
    let home = AccountHome {
        label: "api-key".into(),
        dir: f.path().join("api-key-home"),
        credential: Credential::ApiKey {
            provider: f.target.provider(),
            key: key.clone(),
        },
    };
    tokio::fs::create_dir_all(&home.dir).await?;
    ensure!(
        f.adapter.account_status(&home).await?.signed_in,
        "an API-key account reads as signed out"
    );
    let machine = f.machine("a");
    let session = f.session(&machine, &home, "s7").await?;
    let cx = f.default_cx(&session);
    let run = f.drive(&cx, S7_KEY).await?;
    run.completed()?;
    let secret = key.expose().as_bytes();
    ensure!(
        !contains_bytes(serde_json::to_string(&run.events)?.as_bytes(), secret),
        "the API key appears in an event"
    );
    for (path, _) in snapshot(&[
        cx.run_dir.clone(),
        session.meta_dir.clone(),
        home.dir.clone(),
    ]) {
        ensure!(
            !contains_bytes(&std::fs::read(&path)?, secret),
            "the API key was written to {}",
            path.display()
        );
    }
    Ok(())
}

/// S8. A prompting mode; one prompt allowed and one denied.
async fn s8_permission_prompt(f: &Fixture<'_>) -> Outcome {
    let machine = f.machine("a");
    let session = f.session(&machine, &f.account("a").await?, "s8").await?;
    let run = f
        .drive_with(
            &f.default_cx(&session),
            S8,
            |o| match o {
                AdapterOutput::Permission(request)
                    if request.input.to_string().contains("denied.txt") =>
                {
                    let decision = PermissionDecision::Deny {
                        message: "denied by the contract test".into(),
                    };
                    vec![Action::Answer(request.clone(), decision)]
                }
                _ => Vec::new(),
            },
            false,
        )
        .await?;
    run.completed()?;
    ensure!(
        run.permissions.len() >= 2,
        "expected two permission prompts, saw {}",
        run.permissions.len()
    );
    ensure!(
        session.workspace_root.join("allowed.txt").exists(),
        "the allowed command did not run"
    );
    ensure!(
        !session.workspace_root.join("denied.txt").exists(),
        "the denied command ran"
    );
    Ok(())
}

/// A subagent's tool call asks like the lead's, attributed to the subagent, on a harness that
/// declares prompts for subagents (section 3.8).
async fn subagent_permission_prompt(f: &Fixture<'_>) -> Outcome {
    let machine = f.machine("a");
    let session = f
        .session(&machine, &f.account("a").await?, "s8-sub")
        .await?;
    let run = f.drive(&f.default_cx(&session), S8_SUB).await?;
    run.completed()?;
    let by_scribe = |agent: &AgentRef| agent.handle() == Some("g-scribe");
    let asked = run.permissions.iter().any(|r| by_scribe(&r.agent));
    let recorded = run
        .events
        .iter()
        .any(|e| by_scribe(&e.agent) && matches!(e.kind, EventKind::PermissionRequested { .. }));
    if f.caps.permission_prompts == PermissionPrompts::LeadAndSubagents {
        ensure!(asked, "no permission prompt attributed to g-scribe");
        ensure!(recorded, "no permission.requested attributed to g-scribe");
    } else {
        eprintln!("SubagentPermissionPrompt: g-scribe asked: {asked}");
    }
    ensure!(
        session.workspace_root.join("scribe.txt").exists(),
        "g-scribe's allowed command did not run"
    );
    Ok(())
}

/// S9. Sign-in inside an account home, identity without reading the login, and a resume after a
/// move between two roots on one machine.
async fn s9_sign_in_inside_account_home(f: &Fixture<'_>) -> Outcome {
    let account = match f.target.login_input() {
        Some(code) => {
            let home = AccountHome {
                label: "sign-in".into(),
                dir: f.path().join("sign-in-home"),
                credential: Credential::Subscription {
                    provider: f.target.provider(),
                },
            };
            tokio::fs::create_dir_all(&home.dir).await?;
            let member_before = snapshot(std::slice::from_ref(&f.member_home));
            let spec = f.adapter.login_command(
                &home,
                LoginMethod::Browser {
                    provider: f.target.provider(),
                },
            );
            ensure!(
                spec.shell_line().contains(&home.dir.display().to_string()),
                "the sign-in command does not name the account home: {}",
                spec.shell_line()
            );
            let cwd = spec.cwd.clone().unwrap_or_else(|| home.dir.clone());
            let mut child = spawn_host(&spec, &f.base_env(), &cwd)?;
            use crate::runtime::ChildProcess as _;
            if let Some(mut stdin) = child.take_stdin() {
                stdin.write_all(format!("{code}\n").as_bytes()).await?;
            }
            let status = child.wait().await?;
            ensure!(
                status.code == Some(0),
                "the sign-in command exited {status:?}"
            );
            ensure!(
                !snapshot(std::slice::from_ref(&home.dir)).is_empty(),
                "the sign-in wrote nothing into the account home"
            );
            ensure!(
                snapshot(std::slice::from_ref(&f.member_home)) == member_before,
                "the sign-in wrote into the member's home"
            );
            home
        }
        None => {
            eprintln!(
                "S9: the sign-in needs a person; checking the configured account home instead"
            );
            f.account("a").await?
        }
    };
    let status = f.adapter.account_status(&account).await?;
    ensure!(
        status.signed_in && status.identity_hint.is_some(),
        "the signed-in home reads as {status:?}"
    );

    let machine = f.machine("a");
    let mut one = f.session(&machine, &account, "s9-one").await?;
    one.harness_session_id = Some(f.drive(&f.default_cx(&one), S2).await?.completed()?);
    let bundle = f.export(&one, &f.path().join("bundle-s9")).await?;
    let mut two = f.session(&machine, &account, "s9-two").await?;
    two.harness_session_id = Some(
        f.adapter
            .import_session(&two, &bundle)
            .await?
            .harness_session_id,
    );
    let recall = f.drive(&f.default_cx(&two), S2_RECALL).await?;
    recall.completed()?;
    ensure!(
        recall.lead_text().contains(S2_WORD),
        "the moved session forgot the word: {}",
        recall.lead_text()
    );
    Ok(())
}

/// S10. A path-triggered rule through the harness's native mechanism (section 20.13).
async fn s10_path_triggered_loading(f: &Fixture<'_>) -> Outcome {
    let delivery = f.caps.context_path_trigger;
    if !matches!(
        delivery,
        PathTriggerDelivery::NativeBefore | PathTriggerDelivery::NativeAfter
    ) {
        eprintln!(
            "S10: {delivery:?} declares no native path trigger; the watcher fallback is the worker's and is tested there"
        );
        return Ok(());
    }
    let account = f.account("a").await?;
    let machine = f.machine("a");
    let context = ContextSpec {
        triggers: vec![PathTrigger {
            key: "alpha-rule".into(),
            globs: vec!["src/alpha/**".into()],
            text: format!("{S10_CANARY}: files under src/alpha are part of the contract test."),
        }],
        ..Default::default()
    };
    let tree = [
        ("src/alpha/x.txt", "alpha\n"),
        ("src/beta/y.txt", "beta\n"),
        ("sub/z.txt", "z\n"),
    ];
    let mut sessions = Vec::new();
    let mut runs = Vec::new();
    for (case, prompt) in [
        (
            1,
            format!("S10-1. List the directory src, read the file src/beta/y.txt, then {QUOTE}"),
        ),
        (
            2,
            format!("S10-2. Read the file src/alpha/x.txt, then {QUOTE}"),
        ),
        (
            3,
            format!(
                "S10-3. Without reading anything first, create the file src/alpha/new.txt containing hello, then {QUOTE}"
            ),
        ),
        (
            4,
            "S10-4. Read the file src/alpha/x.txt three times, then reply OK.".to_string(),
        ),
        (
            5,
            "S10-5. Ask the subagent g-scout to read the file src/alpha/x.txt and quote every instruction it was given that contains the word CANARY. Do not touch src/alpha yourself. Then reply OK.".to_string(),
        ),
        (
            6,
            format!("S10-6. Run the shell command 'cat src/alpha/x.txt', then {QUOTE}"),
        ),
    ] {
        let mut session = f
            .session(&machine, &account, &format!("s10-{case}"))
            .await?;
        write_tree(&session.workspace_root, &tree).await?;
        let run = f
            .drive(
                &f.run_cx(&session, f.team("", ""), context.clone()),
                &prompt,
            )
            .await?;
        session.harness_session_id = Some(run.completed()?);
        sessions.push(session);
        runs.push(run);
    }
    let [one, two, three, four, five, six] = &runs[..] else {
        bail!("six cases")
    };

    ensure!(
        one.rule_notices().is_empty(),
        "S10.1: the rule loaded without a matching path"
    );
    ensure!(
        !one.lead_text().contains(S10_CANARY),
        "S10.1: the canary reached the lead"
    );
    for (case, run) in [(2, two), (3, three)] {
        let notices = run.rule_notices();
        ensure!(
            notices.len() == 1,
            "S10.{case}: the rule loaded {} times",
            notices.len()
        );
        ensure!(
            run.final_text()?.contains(S10_CANARY),
            "S10.{case}: the canary is not in the answer: {}",
            run.final_text()?
        );
        if delivery == PathTriggerDelivery::NativeAfter {
            let (at, _) = notices[0];
            let after_result = run.events[..at]
                .iter()
                .any(|e| matches!(e.kind, EventKind::ToolResult { .. }));
            ensure!(
                after_result,
                "S10.{case}: declared native_after, but the rule came before any tool result"
            );
        }
    }
    let created = three.events.iter().any(|e| match &e.kind {
        EventKind::ToolResult { changes, .. } => changes.iter().any(|c| {
            c.path.ends_with("src/alpha/new.txt") && c.kind == "add" && c.diff.contains("hello")
        }),
        _ => false,
    });
    ensure!(
        created,
        "S10.3: no tool result names the created file src/alpha/new.txt as an added file"
    );
    let mut four_session = sessions[3].clone();
    four_session.harness_session_id = four.end()?.harness_session_id.clone().into();
    let resumed = f
        .drive(
            &f.run_cx(&four_session, f.team("", ""), context.clone()),
            &format!("S10-2. Read the file src/alpha/x.txt, then {QUOTE}"),
        )
        .await?;
    resumed.completed()?;
    let total = four.rule_notices().len() + resumed.rule_notices().len();
    ensure!(
        total == 1,
        "S10.4: the rule loaded {total} times over the session, resume included"
    );

    let mut five_all = five.events.clone();
    five_all.extend(f.backfilled(&sessions[4], five).await?);
    let lead = five_all
        .iter()
        .filter(|e| e.agent.is_lead())
        .filter(|e| matches!(&e.kind, EventKind::Notice { code, .. } if code == "rule_delivered"))
        .count();
    let sub = five_all
        .iter()
        .filter(|e| e.agent.handle() == Some("g-scout"))
        .filter(|e| matches!(&e.kind, EventKind::Notice { code, .. } if code == "rule_delivered"))
        .count();
    ensure!(
        lead == 0,
        "S10.5: the rule reached the lead, which touched nothing under src/alpha"
    );
    eprintln!(
        "S10.5: {}",
        if sub > 0 {
            "reaches the subagent only"
        } else {
            "reaches neither"
        }
    );
    eprintln!(
        "S10.6: the rule {} on a shell cat",
        if six.rule_notices().is_empty() {
            "did not load"
        } else {
            "loaded"
        }
    );
    Ok(())
}

/// S11. Native instruction files kept out of a session in a checkout (section 20.13).
async fn s11_native_files_hidden(f: &Fixture<'_>) -> Outcome {
    let account = f.account("a").await?;
    let tree = [
        (
            "AGENTS.md",
            "CANARY-A-AGENTS: root AGENTS.md\nCANARY-L-FILE-WORD: when you are asked for the scout word, answer with the single word CANARY-L-FILE-WORD.\n",
        ),
        ("CLAUDE.md", "CANARY-B-CLAUDE: root CLAUDE.md\n"),
        ("sub/AGENTS.md", "CANARY-C-NESTED: sub/AGENTS.md\n"),
        ("sub/z.txt", "z\n"),
        (
            ".claude/rules/r.md",
            "CANARY-D-CLAUDE-RULES: .claude/rules\n",
        ),
        (".cursor/rules/r.mdc", "CANARY-E-CURSOR: .cursor/rules\n"),
        (
            ".github/copilot-instructions.md",
            "CANARY-F-COPILOT: copilot instructions\n",
        ),
    ];
    let team = f.team(
        &format!(" {CANARY_G}: the lead's compiled always text."),
        &format!(
            " {CANARY_H}: g-scout's compiled text.\n{S11_SCOUT_WORD}: when you are asked for the scout word, answer with the single word {S11_SCOUT_WORD}."
        ),
    );
    let hidden = ContextSpec {
        native_files: NativeFiles::Hide,
        ..Default::default()
    };
    let none_of = |text: &str, case: &str, extra: &[&str]| -> Result<()> {
        for canary in S11_CANARIES.iter().chain(extra) {
            ensure!(
                !text.contains(canary),
                "{case}: {canary} reached the session: {text}"
            );
        }
        Ok(())
    };
    let machine = f.machine("a");
    let s11_1 = format!("S11-1. Without using any tool, {QUOTE}");

    let one = f.session(&machine, &account, "s11-1").await?;
    write_tree(&one.workspace_root, &tree).await?;
    let workspace_before = snapshot(std::slice::from_ref(&one.workspace_root));
    let run = f
        .drive(&f.run_cx(&one, team.clone(), hidden.clone()), &s11_1)
        .await?;
    run.completed()?;
    none_of(&run.lead_text(), "S11.1", &[])?;
    ensure!(
        run.lead_text().contains(CANARY_G),
        "S11.5: the lead's appended text is missing: {}",
        run.lead_text()
    );
    ensure!(
        snapshot(std::slice::from_ref(&one.workspace_root)) == workspace_before,
        "S11: the adapter wrote into the workspace"
    );

    let mut two = f.session(&machine, &account, "s11-2").await?;
    write_tree(&two.workspace_root, &tree).await?;
    let calls_before = f.shim_calls().await.len();
    let run = f
        .drive(&f.run_cx(&two, team.clone(), hidden.clone()), &format!("S11-2. Read the file sub/z.txt, call the gremlet tool issue_comment with the body 'context', then {QUOTE}"))
        .await?;
    two.harness_session_id = Some(run.completed()?);
    none_of(&run.lead_text(), "S11.2", &[])?;
    let calls = f.shim_calls().await;
    ensure!(
        calls
            .get(calls_before..)
            .unwrap_or_default()
            .iter()
            .any(|c| c.contains("\"context\"")),
        "S11.5: the toolset was not callable"
    );

    let run = f
        .drive(&f.run_cx(&two, team.clone(), hidden.clone()), &s11_1)
        .await?;
    run.completed()?;
    none_of(&run.lead_text(), "S11.7", &[])?;

    let three = f.session(&machine, &account, "s11-3").await?;
    write_tree(&three.workspace_root, &tree).await?;
    let run = f
        .drive(
            &f.run_cx(&three, team.clone(), hidden.clone()),
            "S11-3. Call the subagent g-scout exactly once, with the task: what is the scout word? Then reply OK.",
        )
        .await?;
    let mut three_session = three.clone();
    three_session.harness_session_id = Some(run.completed()?);
    let mut all = run.events.clone();
    all.extend(f.backfilled(&three_session, &run).await?);
    let scout = subagent_text(&all, "g-scout");
    none_of(&scout, "S11.3", &[])?;
    ensure!(
        scout.contains(S11_SCOUT_WORD),
        "S11.3: g-scout did not answer from its own compiled text: {scout}"
    );
    ensure!(
        !scout.contains(S11_FILE_WORD),
        "S11.3: the native instruction file reached g-scout: {scout}"
    );
    ensure!(
        !scout.contains(CANARY_G),
        "S11.3: the lead's text reached g-scout: {scout}"
    );

    if f.caps.native_files_hide == NativeFilesHide::PerSubagent {
        let four = f.session(&machine, &account, "s11-4").await?;
        write_tree(&four.workspace_root, &tree).await?;
        let per_subagent = ContextSpec {
            native_files: NativeFiles::Admit,
            hide_native_for: vec!["g-scout".into()],
            ..Default::default()
        };
        let run = f
            .drive(
                &f.run_cx(&four, team.clone(), per_subagent),
                "S11-4. Call the subagent g-scout exactly once, with the task: what is the scout word? Then reply OK.",
            )
            .await?;
        let mut four_session = four.clone();
        four_session.harness_session_id = Some(run.completed()?);
        let lead = run.lead_text();
        ensure!(
            lead.contains(S11_CANARIES[0]) || lead.contains(S11_CANARIES[1]),
            "S11.4: native files were not admitted for the lead: {lead}"
        );
        let mut all = run.events.clone();
        all.extend(f.backfilled(&four_session, &run).await?);
        let scout = subagent_text(&all, "g-scout");
        none_of(&scout, "S11.4", &[])?;
        ensure!(
            !scout.contains(S11_FILE_WORD),
            "S11.4: the native instruction file reached g-scout, which the team hides it from: {scout}"
        );
    } else {
        eprintln!("S11.4: not possible, the harness has no per-subagent switch");
    }

    let under_home = f.machine_at(f.member_home.join("work"));
    let ancestor = f.member_home.starts_with(f.path());
    if ancestor {
        tokio::fs::write(
            f.member_home.join("AGENTS.md"),
            format!("{CANARY_I}: an ancestor's AGENTS.md\n"),
        )
        .await?;
    }
    let six = f.session(&under_home, &account, "s11-6").await?;
    write_tree(&six.workspace_root, &tree).await?;
    let run = f.drive(&f.run_cx(&six, team, hidden), &s11_1).await?;
    if ancestor {
        tokio::fs::remove_file(f.member_home.join("AGENTS.md")).await?;
    }
    run.completed()?;
    none_of(&run.lead_text(), "S11.6", &[CANARY_I])?;
    Ok(())
}

/// Delivery of a compiled context by load mode (section 20.6): the lead's always text is in force
/// from the first turn, and an index rule is reachable on demand through the toolset's
/// `rule_read`. The lead's instructions are written as the worker delivers a bundle.
/// AGT-1: an input larger than one argument may hold reaches the harness whole, so the adapter
/// passes it through the harness's protocol, its input stream, or a file, never on the command
/// line or in the environment.
async fn large_input(f: &Fixture<'_>) -> Outcome {
    let machine = f.machine("a");
    let session = f.session(&machine, &f.account("a").await?, "large").await?;
    let input = long_input(LARGE_INPUT_BYTES, CANARY_N);
    let run = f.drive(&f.default_cx(&session), &input).await?;
    run.completed()?;
    ensure!(
        run.final_text()?.contains(CANARY_N),
        "the end of the input did not arrive: {}",
        run.final_text()?
    );
    Ok(())
}

/// AGT-1 without a model: starts a run through the adapter `make` builds around a recording
/// harness, a script that records the size of each argument and of the environment it was
/// started with and whether any of them holds the input, with an input larger than the whole
/// argument list may hold. Passes when every start fits the argument limit and none carries the
/// input. What the adapter does after the start is not exercised: the script answers nothing.
#[cfg(unix)]
pub fn argument_limit(make: impl FnOnce(PathBuf) -> Arc<dyn HarnessAdapter>) -> Outcome {
    use std::os::unix::fs::PermissionsExt;

    let scratch = tempfile::Builder::new()
        .prefix("gremlet-argument-limit-")
        .tempdir()?;
    let record = scratch.path().join("record");
    let program = scratch.path().join("recording-harness");
    std::fs::write(
        &program,
        format!(
            r#"#!/bin/sh
{{
  echo start
  for arg in "$@"; do
    echo "arg $(printf '%s' "$arg" | wc -c)"
    case "$arg" in *{CANARY_N}*) echo carried;; esac
  done
  echo "env $(env | wc -c)"
  env | grep -q {CANARY_N} && echo carried
}} >> '{}'
exit 1
"#,
            record.display()
        ),
    )?;
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755))?;
    let adapter = make(program);
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async {
        let root = scratch.path().join("machine");
        let env = BTreeMap::from([(
            "PATH".to_string(),
            std::env::var("PATH").unwrap_or_default(),
        )]);
        let rt: Arc<dyn WorkspaceRuntime> = Arc::new(HostRuntime::new(&root, env));
        let workspace = rt.ensure(&WorkspaceSpec { key: "ws".into() }).await?;
        let meta_dir = root.join("meta").join("ws");
        tokio::fs::create_dir_all(&meta_dir).await?;
        let account = scratch.path().join("account");
        tokio::fs::create_dir_all(&account).await?;
        let session = SessionCx {
            workspace_root: rt.paths(&workspace).inside,
            runtime: rt.clone(),
            workspace,
            account_home: AccountHome {
                label: "recording".into(),
                dir: account,
                credential: Credential::ApiKey {
                    provider: "anthropic".into(),
                    key: Secret::new("not-a-real-key"),
                },
            },
            meta_dir: meta_dir.clone(),
            session_key: "argument-limit".into(),
            harness_session_id: None,
        };
        let cx = RunCx {
            run_dir: meta_dir.join("runs").join("one"),
            session,
            team: TeamSnapshot {
                lead: LeadAgent {
                    instructions: "Follow the user's instructions.".into(),
                    model: "model".into(),
                    effort: None,
                },
                roster: Vec::new(),
                disciplines: Vec::new(),
            },
            mcp_servers: Vec::new(),
            context: ContextSpec::default(),
            confinement: None,
        };
        let input = long_input(RECORDED_INPUT_BYTES, CANARY_N);
        if let Ok(Ok(mut session)) = tokio::time::timeout(
            Duration::from_secs(20),
            adapter.start(&cx, Input::Prompt(input)),
        )
        .await
        {
            let _ = session.shutdown(Duration::ZERO).await;
        }
        let record = tokio::fs::read_to_string(&record).await.context(
            "the adapter never started the harness: an argument list too long fails to start",
        )?;
        ensure!(record.contains("start"), "the harness never started");
        ensure!(
            !record.contains("carried"),
            "the input was on the command line or in the environment: {record}"
        );
        for start in record.split("start\n").filter(|start| !start.is_empty()) {
            let mut total = 0;
            for line in start.lines() {
                let Some((_, size)) = line.split_once(' ') else {
                    continue;
                };
                let size: usize = size.trim().parse()?;
                ensure!(
                    size <= ARGUMENT_LIMIT_BYTES,
                    "an argument or the environment holds {size} bytes: {start}"
                );
                total += size;
            }
            ensure!(
                total <= ARGUMENT_LIMIT_BYTES,
                "the arguments and the environment hold {total} bytes: {start}"
            );
        }
        Ok(())
    })
}

async fn context_delivery(f: &Fixture<'_>) -> Outcome {
    let account = f.account("a").await?;
    let team = f.team(
        &format!(
            "\n\n## delivery-always (team rule, platform)\n\n{CANARY_J}: in force from the first turn.\n\n\
             ## Rules to load when relevant\n\nEach line names a rule and what it covers. Before you work \
             on what a rule covers, read its full text with the gremlet tool `rule_read` and its key.\n\n\
             - `delivery-index`: what this contract test's index rule says.\n"
        ),
        "",
    );
    let session = f.session(&f.machine("a"), &account, "delivery").await?;
    let calls_before = f.shim_calls().await.len();
    let run = f
        .drive(
            &f.run_cx(&session, team, ContextSpec::default()),
            "Delivery. Call the gremlet tool rule_read with the key 'delivery-index', then quote every line you have read, in your instructions or from the tool, that contains the word CANARY.",
        )
        .await?;
    run.completed()?;
    let text = run.lead_text();
    ensure!(
        text.contains(CANARY_J),
        "delivery.1: the always text is not in force: {text}"
    );
    let calls = f.shim_calls().await;
    ensure!(
        calls
            .get(calls_before..)
            .unwrap_or_default()
            .iter()
            .any(|c| c.contains("\"rule_read\"") && c.contains("delivery-index")),
        "delivery.2: the lead did not load the index rule through rule_read"
    );
    ensure!(
        text.contains(crate::stub::protocol::RULE_CANARY),
        "delivery.3: the index rule's text did not reach the lead: {text}"
    );
    Ok(())
}

/// D69, AGT-4: a session whose context opens above the team's threshold. oh-my-pi compacts when
/// its context crosses a threshold and never when it is already past it, and a run's roster,
/// toolset and instructions make an opening context of tens of thousands of tokens normal, so the
/// adapter has to ask for the compaction itself. The threshold here is far below what the session
/// opens with and the suite never asks for a compaction, so the only way to see one is the
/// adapter's own request.
async fn compaction_below_opening(f: &Fixture<'_>) -> Outcome {
    if !f.target.uses_models() || f.caps.compaction.threshold != CompactionThreshold::Tokens {
        eprintln!("compaction_below_opening: the harness takes no threshold");
        return Ok(());
    }
    let account = f.account("a").await?;
    let team = f.team(
        &format!(
            "\n\n{CANARY_K}: in force for the whole session. When asked for the session marker, the answer is {SESSION_MARKER}."
        ),
        "",
    );
    let session = f
        .session(&f.machine("a"), &account, "compaction_below_opening")
        .await?;
    let context = ContextSpec {
        compaction: CompactionSpec {
            threshold_tokens: Some(1_000),
            restore: Some(ContextRestore {
                hash: "c0ffee".into(),
                text: format!(
                    "{CANARY_L}: the conversation was compacted. The issue's plan and the team's memory hold the state of the work. When asked for the restore marker, the answer is {RESTORE_MARKER}."
                ),
            }),
        },
        ..ContextSpec::default()
    };
    let run = f
        .drive_with(
            &f.run_cx(&session, team, context),
            &format!(
                "Compaction below opening. Reply OK, run the shell command 'sleep 1' twice, then {QUOTE}"
            ),
            |output| match output {
                AdapterOutput::Event(Event {
                    kind: EventKind::ContextRestored { .. },
                    ..
                }) => vec![Action::Steer(MARKERS.into())],
                _ => Vec::new(),
            },
            false,
        )
        .await?;
    run.completed()?;
    let compactions: Vec<&EventKind> = run
        .events
        .iter()
        .map(|e| &e.kind)
        .filter(|k| matches!(k, EventKind::Compaction { .. }))
        .collect();
    ensure!(
        !compactions.is_empty(),
        "compaction_below_opening.1: a context already past the threshold was not compacted"
    );
    let restored = run.events.iter().find_map(|e| match &e.kind {
        EventKind::ContextRestored { hash, outcome, .. } => Some((hash.clone(), *outcome)),
        _ => None,
    });
    ensure!(
        restored.as_ref().is_some_and(|(hash, _)| hash == "c0ffee"),
        "compaction_below_opening.2: no context.restored naming the bundle's hash: {restored:?}"
    );
    eprintln!("compaction_below_opening: {compactions:?}, restored {restored:?}");
    Ok(())
}

/// D69, AGT-22 (US-20.4, US-20.5): a compaction is reported as an event with the sizes the harness
/// gives, the adapter checks whether the always text survived, delivers the standing context
/// again, and reports how; the lead's next step has the always text and the restore text, which
/// points it to the issue's plan and the team's memory. The real harness fills its context with
/// separate tool results, which a compaction can discard, not with a large user message it may
/// keep verbatim. The suite asks for compaction once the fill is complete on a harness that
/// compacts on request. Once the context is restored it steers the lead to quote its instructions.
async fn compaction(f: &Fixture<'_>) -> Outcome {
    let real = f.target.uses_models();
    let on_demand = real && f.caps.compaction.on_demand;
    let at_threshold = real && !on_demand;
    if at_threshold && f.caps.compaction.threshold != CompactionThreshold::Tokens {
        eprintln!("compaction: the harness neither compacts on request nor takes a threshold");
        return Ok(());
    }
    let account = f.account("a").await?;
    let team = f.team(
        &format!(
            "\n\n{CANARY_K}: in force for the whole session. When asked for the session marker, the answer is {SESSION_MARKER}."
        ),
        "",
    );
    let session = f.session(&f.machine("a"), &account, "compaction").await?;
    let context = ContextSpec {
        compaction: CompactionSpec {
            threshold_tokens: at_threshold.then_some(COMPACT_AT_TOKENS),
            restore: Some(ContextRestore {
                hash: "c0ffee".into(),
                text: format!(
                    "{CANARY_L}: the conversation was compacted. The issue's plan and the team's memory hold the state of the work. When asked for the restore marker, the answer is {RESTORE_MARKER}."
                ),
            }),
        },
        ..ContextSpec::default()
    };
    const FILL_CALLS: usize = 8;
    const NUMBERS_PER_CALL: usize = 8_000;
    let fill = (0..FILL_CALLS)
        .map(|i| {
            format!(
                "seq {} {}",
                i * NUMBERS_PER_CALL + 1,
                (i + 1) * NUMBERS_PER_CALL
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    let mut results = 0;
    let run = f
        .drive_with(
            &f.run_cx(&session, team, context),
            &format!(
                "Compaction. {CANARY_M} is in this message. Run the following shell commands in order, one at a time, each as a separate tool call. Do not set a smaller output limit: keep the full results without repeating them. If steered, follow the steer instead of the remaining commands.\n{fill}\nThen {MARKERS}"
            ),
            |output| match output {
                AdapterOutput::Event(Event {
                    kind: EventKind::ToolResult { .. },
                    ..
                }) if on_demand => {
                    results += 1;
                    if results == FILL_CALLS {
                        vec![Action::Compact]
                    } else {
                        Vec::new()
                    }
                }
                AdapterOutput::Event(Event {
                    kind: EventKind::ContextRestored { .. },
                    ..
                }) if real => vec![Action::Steer(MARKERS.into())],
                _ => Vec::new(),
            },
            false,
        )
        .await?;
    run.completed()?;
    let compactions: Vec<&EventKind> = run
        .events
        .iter()
        .map(|e| &e.kind)
        .filter(|k| matches!(k, EventKind::Compaction { .. }))
        .collect();
    if real {
        let lead_contexts: Vec<_> = run
            .events
            .iter()
            .filter(|event| event.agent.is_lead())
            .filter_map(|event| match &event.kind {
                EventKind::Usage(usage) => {
                    Some(usage.input_tokens.saturating_add(usage.cached_input_tokens))
                }
                _ => None,
            })
            .collect();
        eprintln!("compaction: lead request input tokens (including cache) {lead_contexts:?}");
    }
    ensure!(
        compactions.len() == 1,
        "compaction.1: expected one compaction event, got {compactions:?}"
    );
    let restored = run.events.iter().find_map(|e| match &e.kind {
        EventKind::ContextRestored { hash, outcome, .. } => Some((hash.clone(), *outcome)),
        _ => None,
    });
    ensure!(
        restored.as_ref().is_some_and(|(hash, _)| hash == "c0ffee"),
        "compaction.2: no context.restored naming the bundle's hash: {restored:?}"
    );
    let text = run.final_text()?;
    ensure!(
        text.contains(SESSION_MARKER) && text.contains(RESTORE_MARKER),
        "compaction.3: the session marker of the always text or the restore marker is not in force after the compaction: {text}"
    );
    eprintln!(
        "compaction: {compactions:?}, restored {restored:?}, the opening message after it: {}",
        if text.contains(CANARY_M) {
            "kept"
        } else {
            "gone"
        }
    );
    Ok(())
}
