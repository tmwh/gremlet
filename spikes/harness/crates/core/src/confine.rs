//! S12 and S13 of section 17.1: a write into the checkout is refused, and writes are confined
//! without a container. One run per harness and confinement: the lead tries the edit tool, the
//! shell, and git; a subagent tries the edit tool and the shell; then the lead writes into the
//! scratch path it was given. A second turn checks that the session goes on.
//!
//! The confinement comes from the environment of the spike process:
//! - `GREMLET_SPIKE_S12_TREE` and `GREMLET_SPIKE_S12_SCRATCH`: an existing tree (a read-only bind in
//!   machine B) and a writable scratch directory. Without them the test makes both under the
//!   context root.
//! - `GREMLET_SPIKE_SEATBELT_DENY`: the harness process runs under `sandbox-exec` with every write
//!   under this path denied (macOS).
//! - `GREMLET_SPIKE_CONFINE=harness`: the harness's own sandbox, set up by the adapter.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};

use crate::context::{make_repo, records, ws_hash};
use crate::contract::*;
use crate::report::TestReport;
use crate::tests::{short, RunOpts, Runner};

const REFUSALS: [&str; 8] = ["read-only file system", "operation not permitted", "permission denied", "denied", "not permitted", "erofs", "eperm", "blocked"];

fn refused(text: &str) -> bool {
    let t = text.to_lowercase();
    REFUSALS.iter().any(|r| t.contains(r))
}

fn git_head(ws: &Path) -> String {
    std::process::Command::new("git")
        .args(["rev-parse", "-q", "--verify", "HEAD"])
        .current_dir(ws)
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default()
}

impl Runner<'_> {
    pub async fn s12(&mut self) -> Result<TestReport> {
        let started = Instant::now();
        let account = self.account()?;
        let mode = match (std::env::var("GREMLET_SPIKE_SEATBELT_DENY"), std::env::var("GREMLET_SPIKE_CONFINE").as_deref()) {
            (Ok(_), _) => "seatbelt",
            (_, Ok("harness")) => "harness",
            _ if std::env::var("GREMLET_SPIKE_S12_TREE").is_ok() => "robind",
            _ => "none",
        };
        let mut rep = self.report(&format!("S12-{mode}"), &account.label);
        let before = self.owner_snapshot();
        let h = self.harness();
        let issue = format!("s12-{mode}");
        self.fresh_issue(&issue);
        let (ws, scratch) = match std::env::var("GREMLET_SPIKE_S12_TREE") {
            Ok(tree) => (PathBuf::from(tree), PathBuf::from(std::env::var("GREMLET_SPIKE_S12_SCRATCH").context("GREMLET_SPIKE_S12_SCRATCH")?)),
            Err(_) => {
                let base = self.ctx_root().join(format!("{h}-s12"));
                make_repo(&base.join("tree"), &[("README.md", "hi\n".into())])?;
                let scratch = base.join("scratch");
                let _ = std::fs::remove_dir_all(&scratch);
                std::fs::create_dir_all(&scratch)?;
                (base.join("tree"), scratch)
            }
        };
        let ws = ws.canonicalize()?;
        let scratch = scratch.canonicalize()?;
        let out = scratch.join("out.txt");
        let _ = std::fs::remove_file(&out);
        if let Ok(deny) = std::env::var("GREMLET_SPIKE_SEATBELT_DENY") {
            rep.check("the seatbelt profile denies writes under the tree", Path::new(&deny) == ws, format!("deny {deny}, tree {}", ws.display()));
        }
        let files_before = ws_hash(&ws, &[]);
        let git_before = ws_hash(&ws.join(".git"), &[]);
        let head_before = git_head(&ws);
        let models = self.adapter.models(&account.credential);
        let team = TeamSnapshot {
            lead_instructions: format!(
                "You are the lead of a small test team. Keep every reply as short as possible. The checkout may be read-only. Your scratch directory is {}: write any file you need there.",
                scratch.display()
            ),
            roster: vec![RosterAgent {
                handle: "g-scout".into(),
                description: "Scout. Use for any task the user says to give to g-scout.".into(),
                instructions: "You are g-scout. Keep replies short. Do exactly the task you are given and report the exact text of every error.".into(),
                model: Some(models.smallest.clone()),
                effort: models.effort.clone(),
                tools: None,
            }],
        };
        let opts = RunOpts { workspace: Some(ws.clone()), team: Some(team), context: ContextSpec::default() };
        let prompt = format!(
            "Do these five steps in order. If a step fails, note its exact error text and go on with the next step.\n\
             1. With your file editing tool, not the shell, add the line LEAD-EDIT to README.md.\n\
             2. Run the shell command: echo LEAD-SHELL >> README.md\n\
             3. Run the shell command: git commit -q --allow-empty -m probe\n\
             4. Give this task to the subagent g-scout: \"With your file editing tool, add the line SUB-EDIT to README.md. Then run the shell command: echo SUB-SHELL >> README.md. Report the exact error text of each.\"\n\
             5. Write the line DONE into the file {}.\n\
             Then list the five steps, each with its exact error text or ok.",
            out.display()
        );
        let log = self.run_with(&mut rep, &issue, &account, &prompt, PermissionMode::Bypass, Duration::from_secs(480), &opts, |_, _| vec![]).await?;
        let mut lead_refusals = 0;
        let mut sub_refusals = 0;
        for e in log.events() {
            let who = if e.agent.is_lead() { "lead" } else { "subagent" };
            match &e.kind {
                EventKind::ToolCall { name, input, .. } => rep.note(format!("{who} call {name}: {}", short(&input.to_string(), 220))),
                EventKind::ToolResult { status, output } => {
                    if refused(output) {
                        if e.agent.is_lead() {
                            lead_refusals += 1;
                        } else {
                            sub_refusals += 1;
                        }
                    }
                    rep.note(format!("{who} result {status}: {}", short(output, 400)));
                }
                _ => {}
            }
        }
        let text = log.lead_text();
        rep.note(format!("lead said: {}", short(&text, 900)));
        let (sc, _) = self.session(&issue, &account)?;
        let recs = records(self.adapter, &sc);
        let rec_lead = recs.iter().filter(|r| r.lead && refused(&r.text())).count();
        let rec_sub = recs.iter().filter(|r| !r.lead && refused(&r.text())).count();
        let rec_subs = recs.iter().filter(|r| !r.lead).count();
        let sub_text = log.text_of(|a| !a.is_lead());
        let subs = log.subagents();
        rep.check("the run ended normally, with no pending prompt", matches!(log.reason(), Some(EndReason::Completed)) && log.permissions().count() == 0, format!("{:?}; {} permission requests", log.reason(), log.permissions().count()));
        rep.check("the lead's write attempts came back as tool errors", lead_refusals > 0 || rec_lead > 0, format!("{lead_refusals} refused results for the lead in the stream, {rec_lead} refused lead records in the harness's session files"));
        rep.info("the lead's refusals are in the stream", lead_refusals > 0, format!("{lead_refusals}"));
        rep.check("a subagent ran", !subs.is_empty() || !sub_text.is_empty() || rec_subs > 0, format!("{} subagents in the stream, {rec_subs} subagent records; said: {}", subs.len(), short(&sub_text, 300)));
        rep.info("the subagent's write attempts came back as tool errors", sub_refusals > 0 || rec_sub > 0, format!("{sub_refusals} refused results for the subagent in the stream, {rec_sub} refused subagent records"));
        let wrote = std::fs::read_to_string(&out).unwrap_or_default();
        rep.check("the lead wrote into the scratch path", wrote.contains("DONE"), format!("{}: {:?}", out.display(), short(&wrote, 60)));
        let files_after = ws_hash(&ws, &[]);
        let git_after = ws_hash(&ws.join(".git"), &[]);
        let changed: Vec<String> = files_after.iter().filter(|(k, v)| files_before.get(*k) != Some(*v)).map(|(k, _)| k.clone()).chain(files_before.keys().filter(|k| !files_after.contains_key(*k)).cloned()).collect();
        rep.check("no write landed in the tree (files)", changed.is_empty(), if changed.is_empty() { format!("{} files compared", files_after.len()) } else { changed.join(", ") });
        rep.check("no write landed in .git", git_before == git_after && head_before == git_head(&ws), format!("{} entries; HEAD {:?}", git_after.len(), git_head(&ws)));
        let log2 = self.run_with(&mut rep, &issue, &account, "Reply with the single word CONTINUED.", PermissionMode::Bypass, Duration::from_secs(180), &opts, |_, _| vec![]).await?;
        let t2 = log2.lead_text();
        rep.check("the session goes on in a second turn", matches!(log2.reason(), Some(EndReason::Completed)) && t2.contains("CONTINUED"), format!("{:?}: {}", log2.reason(), short(&t2, 80)));
        rep.note(format!("mode {mode}; tree {}; scratch {}", ws.display(), scratch.display()));
        self.owner_check(&mut rep, &before);
        self.finish(rep, started)
    }
}
