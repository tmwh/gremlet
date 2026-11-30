//! Test reports: one JSON file per test, and one line per run attempt in a usage ledger.

use std::io::Write;
use std::path::Path;

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::contract::UsageTotals;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Pass,
    PassWithWorkaround,
    Fail,
    Blocked,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Check {
    pub name: String,
    pub ok: bool,
    /// False for a check that is recorded but does not decide the verdict.
    pub required: bool,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TestReport {
    pub test: String,
    pub harness: String,
    pub harness_version: String,
    pub machine: String,
    pub account: String,
    pub verdict: Verdict,
    pub blocked_reason: Option<String>,
    pub checks: Vec<Check>,
    pub workarounds: Vec<String>,
    pub notes: Vec<String>,
    /// Prompts sent to the model by this test (run attempts plus steers).
    pub prompts: u32,
    pub usage: UsageTotals,
    pub duration_s: f64,
}

impl TestReport {
    pub fn new(test: &str, harness: &str, version: &str, machine: &str, account: &str) -> TestReport {
        TestReport {
            test: test.into(),
            harness: harness.into(),
            harness_version: version.into(),
            machine: machine.into(),
            account: account.into(),
            verdict: Verdict::Fail,
            blocked_reason: None,
            checks: Vec::new(),
            workarounds: Vec::new(),
            notes: Vec::new(),
            prompts: 0,
            usage: UsageTotals::default(),
            duration_s: 0.0,
        }
    }
    pub fn check(&mut self, name: &str, ok: bool, detail: impl Into<String>) -> bool {
        self.checks.push(Check { name: name.into(), ok, required: true, detail: detail.into() });
        ok
    }
    pub fn info(&mut self, name: &str, ok: bool, detail: impl Into<String>) -> bool {
        self.checks.push(Check { name: name.into(), ok, required: false, detail: detail.into() });
        ok
    }
    pub fn note(&mut self, text: impl Into<String>) {
        self.notes.push(text.into());
    }
    pub fn finish(&mut self) {
        if self.blocked_reason.is_some() {
            self.verdict = Verdict::Blocked;
        } else if self.checks.iter().any(|c| c.required && !c.ok) || self.checks.is_empty() {
            self.verdict = Verdict::Fail;
        } else if !self.workarounds.is_empty() {
            self.verdict = Verdict::PassWithWorkaround;
        } else {
            self.verdict = Verdict::Pass;
        }
    }
    pub fn write(&self, dir: &Path) -> Result<()> {
        std::fs::create_dir_all(dir)?;
        std::fs::write(dir.join(format!("{}.json", self.test)), serde_json::to_vec_pretty(self)?)?;
        let mut ledger = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("ledger.jsonl"))?;
        writeln!(
            ledger,
            "{}",
            serde_json::json!({"test": self.test, "verdict": self.verdict, "prompts": self.prompts, "usage": self.usage, "account": self.account, "duration_s": self.duration_s})
        )?;
        Ok(())
    }
    pub fn print(&self) {
        println!("== {} {} on machine {} ({}): {:?}", self.harness, self.test, self.machine, self.account, self.verdict);
        if let Some(r) = &self.blocked_reason {
            println!("   blocked: {r}");
        }
        for c in &self.checks {
            let mark = if c.ok { "ok  " } else if c.required { "FAIL" } else { "info" };
            println!("   [{mark}] {}: {}", c.name, c.detail);
        }
        for w in &self.workarounds {
            println!("   workaround: {w}");
        }
        for n in &self.notes {
            println!("   note: {n}");
        }
        println!(
            "   prompts={} model_requests={} in={} out={} cached={} cost={:?} {:.1}s",
            self.prompts, self.usage.model_requests, self.usage.input_tokens, self.usage.output_tokens, self.usage.cached_input_tokens, self.usage.cost_usd, self.duration_s
        );
    }
}
