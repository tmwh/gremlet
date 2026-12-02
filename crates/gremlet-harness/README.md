# gremlet-harness

The harness adapter contract of [docs/architecture.md](../../docs/architecture.md) section 3.3, as code, with a stub harness and the contract test suite.

- `HarnessAdapter` and `HarnessSession` (section 3.3), `Capabilities` (section 3.4 plus the context flags of section 20.6), the event vocabulary of section 11.1, the session bundle types of section 6, and the workspace runtime interface of section 7.1 through which an adapter starts its harness.
- `stub`: `gremlet-stub-harness`, a small program that speaks one adapter's protocol (JSON lines on standard input and output) from a script instead of a model, and `StubAdapter` for it.
- `suite`: the contract suite, one test per spike scenario S1 to S11 (section 17.1), one for a subagent's permission prompt, one for context delivery, one for compaction, and one for a harness's native web fetch (`native_fetch`: a harness that declares one fetches a page with a built-in tool), written against `HarnessAdapter` only.

Adapters for real harnesses live in the `gremlet-harness-*` crates and depend on this crate only (section 16.1).

## Running the suite against the stub

```sh
cargo nextest run -p gremlet-harness
```

`tests/contract.rs` runs the fifteen tests against the stub. They need no model, account, or network, and run in CI as part of `just test`.

## Running the suite against a real harness

The same fifteen tests run against a real, pinned harness when an environment variable selects it. They spend model turns on a signed-in account, so they never run in CI: a target that uses models is skipped whenever `CI` is set, and otherwise unless `GREMLET_CONTRACT_HARNESS` names it.

An adapter crate opts in with an `EnvTarget` (`src/env_target.rs`) and one line in its own `tests/contract.rs`:

```rust
gremlet_harness::contract_suite!(gremlet_harness_claude_code::contract_target());
```

`EnvTarget` reads its settings from the environment:

| Variable                                                 | Meaning                                                                                                                                     |
| -------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------- |
| `GREMLET_CONTRACT_BIN`                                   | The pinned harness binary; each adapter has a default.                                                                                      |
| `GREMLET_CONTRACT_ACCOUNT_HOME`                          | An account home the member already signed in to. Without it, every run uses an API-key account in a fresh home under the test's directory.  |
| `GREMLET_CONTRACT_API_KEY`                               | An API key: for S7's second half, and for every run when no account home is given. It reaches the harness only as the adapter's credential. |
| `GREMLET_CONTRACT_MODEL`, `_MODEL_SMALL`, `_MODEL_LARGE` | The lead's and the two roster models, overriding the adapter's cheapest defaults.                                                           |
| `GREMLET_CONTRACT_EFFORT`                                | The reasoning effort of the lead and both roster agents, overriding the adapter's default.                                                  |
| `GREMLET_CONTRACT_PROVIDER`                              | The provider of the account's credential, overriding the target's: oh-my-pi's subscription login is `openai-codex`.                         |
| `GREMLET_CONTRACT_SHIM`                                  | The `gremlet-stub-harness` binary that serves the logging MCP server; by default the nearest one above the test binary.                     |
| `GREMLET_CONTRACT_REQUIRE`                               | Fail a test whose target is not selected instead of skipping it, so that a scheduled job cannot pass on a suite that never ran.             |
| `GREMLET_CONTRACT_KEEP`                                  | Keep each test's directory (run logs, session files) and print where it is.                                                                 |

On a machine where that account is signed in:

```sh
cargo build -p gremlet-harness --bin gremlet-stub-harness
GREMLET_CONTRACT_HARNESS=claude-code \
GREMLET_CONTRACT_ACCOUNT_HOME=/path/to/account-home \
cargo test -p gremlet-harness-claude-code --test contract -- --test-threads=1
```

The value of `GREMLET_CONTRACT_HARNESS` is the target's `name()`, which is the adapter's name: `claude-code`, `codex`, or `omp`. A real target prints each run's model requests and reported cost.

The nightly job runs the same suite as acceptance test US-15.8 through `e2e/real-cases/US-15.8.mjs`, on an API key and the pinned model of `e2e/real-readme.md`; all three adapters have a contract target, and the entry waits only for G7.

Against a real harness, S6 moves the session between two workspace roots on one machine and account home, because an account home is never copied; S9 checks the configured account home instead of signing in, because sign-in needs a person; and cases that only record a result (S10.5, S10.6, S11.4 without a per-subagent switch) print it instead of failing.

## What an adapter must report for the suite

- Exactly one `Ended`, when the harness is quiescent; a killed process ends as `HarnessError { code: "process_exited", retryable: true }`.
- `deliver` returns `NotRunning` when no turn is active, instead of starting a new one.
- A natively delivered path-triggered rule as a `notice` event with code `rule_delivered` and the rule key as its text, attributed to the agent that received it (S10).
- The same item ids from `backfill` as from the stream, so that backfill returns only what the stream missed.
