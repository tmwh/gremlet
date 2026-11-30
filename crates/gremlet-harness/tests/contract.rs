//! The contract suite against the stub harness. Runs in CI; needs no model, account, or network.

gremlet_harness::contract_suite!(gremlet_harness::stub::StubTarget::new(env!(
    "CARGO_BIN_EXE_gremlet-stub-harness"
)));
