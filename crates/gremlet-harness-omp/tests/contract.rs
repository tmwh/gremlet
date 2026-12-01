//! US-15.8: the contract suite against the real, pinned oh-my-pi. It spends model turns, so it
//! runs only when `GREMLET_CONTRACT_HARNESS=omp` is set outside CI (crates/gremlet-harness
//! README); the nightly job runs it through e2e/real-cases/US-15.8.mjs.

gremlet_harness::contract_suite!(gremlet_harness_omp::contract_target());
