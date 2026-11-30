//! A stub harness: a small scripted program, `gremlet-stub-harness`, that speaks one adapter's
//! protocol, and the adapter for it. It stands in for a real harness wherever a test must not
//! spend model tokens (section 16.3): the contract suite in CI and, later, the end-to-end suite.
//!
//! The stub behaves like the real harnesses in the ways the contract cares about. It keeps a
//! config root (`STUB_CONFIG_DIR`, else the member's `~/.stub`) with a login and append-only
//! session files, resumes by id from any working directory and records the move itself, runs
//! roster subagents with their own instructions and models, calls stdio MCP servers, asks for
//! permission, takes steers at step boundaries, reads native instruction files (`AGENTS.md`,
//! `CLAUDE.md`, other tools' rule files) from the checkout and its ancestors unless told not to,
//! and delivers path-triggered rules after the touching tool's result. What it says and which
//! tools it calls come from a [`Script`](protocol::Script) instead of a model.

mod adapter;
pub mod protocol;
mod target;

pub use adapter::StubAdapter;
pub use target::StubTarget;
