//! AGT-1 without a model: Claude Code is started through its adapter around a recording harness
//! with an input larger than the whole argument list may hold, and nothing of that input is on
//! its command line or in its environment. It does not run the real Claude Code.

#![cfg(unix)]

use std::sync::Arc;

use gremlet_harness_claude_code::ClaudeCode;

#[test]
fn agt_1_no_unbounded_input_on_the_command_line() -> gremlet_harness::suite::Outcome {
    gremlet_harness::suite::argument_limit(|program| Arc::new(ClaudeCode::new(program)))
}
