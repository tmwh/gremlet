# gremlet-harness

The harness adapter contract of [docs/architecture.md](../../docs/architecture.md) section 3.3, as code, with a stub harness and the contract test suite.

- `HarnessAdapter` and `HarnessSession` (section 3.3), `Capabilities` (section 3.4 plus the context flags of section 20.6), the event vocabulary of section 11.1, the session bundle types of section 6, and the workspace runtime interface of section 7.1 through which an adapter starts its harness.
- `stub`: `gremlet-stub-harness`, a small program that speaks one adapter's protocol (JSON lines on standard input and output) from a script instead of a model, and `StubAdapter` for it.
- `suite`: the contract suite, one test per spike scenario S1 to S11 (section 17.1), written against `HarnessAdapter` only.

Adapters for real harnesses live in the `gremlet-harness-*` crates and depend on this crate only (section 16.1).

## Running the suite against the stub

```sh
cargo nextest run -p gremlet-harness
```

`tests/contract.rs` runs the eleven tests against the stub. They need no model, account, or network, and run in CI as part of `just test`.

## Running the suite against a real harness

The same eleven tests run against a real, pinned harness when an environment variable selects it. They spend model turns on a signed-in account, so they never run in CI: a target that uses models is skipped whenever `CI` is set, and otherwise unless `GREMLET_CONTRACT_HARNESS` names it.

An adapter crate opts in with a `Target` and one line in its own `tests/contract.rs`:

```rust
gremlet_harness::contract_suite!(my_adapter::contract::RealTarget::from_env());
```

`Target` supplies the adapter, the models to use (the cheapest the harness offers), the account home to run in, the member's own configuration to compare before and after, a logging MCP server for the toolset (`gremlet-stub-harness mcp-shim --log <file>` serves), and optionally an API key for S7. A target reads its settings from the environment; the suggested names are `GREMLET_CONTRACT_BIN` (the pinned harness binary), `GREMLET_CONTRACT_ACCOUNT_HOME` (an account home the member already signed in to), `GREMLET_CONTRACT_MODEL`, and `GREMLET_CONTRACT_API_KEY`. Then, on a machine where that account is signed in:

```sh
GREMLET_CONTRACT_HARNESS=claude-code \
GREMLET_CONTRACT_BIN=/path/to/claude-2.1.286 \
GREMLET_CONTRACT_ACCOUNT_HOME=/path/to/account-home \
cargo nextest run -p gremlet-harness-claude-code --test contract
```

The value of `GREMLET_CONTRACT_HARNESS` is the target's `name()`, which is the adapter's name: `claude-code`, `codex`, or `omp`. The three real adapters are M1 work; until they are ported from `spikes/harness`, the stub is the only target in the workspace.

Against a real harness, S6 moves the session between two workspace roots on one machine and account home, because an account home is never copied; S9 checks the configured account home instead of signing in, because sign-in needs a person; and cases that only record a result (S10.5, S10.6, S11.4 without a per-subagent switch) print it instead of failing.

## What an adapter must report for the suite

- Exactly one `Ended`, when the harness is quiescent; a killed process ends as `HarnessError { code: "process_exited", retryable: true }`.
- `deliver` returns `NotRunning` when no turn is active, instead of starting a new one.
- A natively delivered path-triggered rule as a `notice` event with code `rule_delivered` and the rule key as its text, attributed to the agent that received it (S10).
- The same item ids from `backfill` as from the stream, so that backfill returns only what the stream missed.
