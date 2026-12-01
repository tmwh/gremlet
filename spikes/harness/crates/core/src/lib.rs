//! Shared code of the M0 harness spike: the contract draft, the process plumbing, the session
//! bundle and checkpoint helpers, and tests S1 to S8 written once against the contract.

pub mod bundle;
pub mod checkpoint;
pub mod cli;
pub mod confine;
pub mod context;
pub mod contract;
pub mod drive;
pub mod layout;
pub mod owner;
pub mod process;
pub mod profile;
pub mod report;
pub mod tests;

pub use contract::*;
pub use profile::*;
