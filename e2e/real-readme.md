# Nightly real acceptance

The workflow runs only on scheduled events on `tmwh/gremlet`'s `master`. A run
with no ready cases or missing provider keys is a skip, not an acceptance pass.
`US-15.8` runs a contract suite; `US-10.3`, `US-14.5`, `US-15.7` and `US-20.7`
each drive a real platform, so the nightly job gives them a Postgres service,
builds the server and the worker, and raises the per-entrypoint timeout with
`GREMLET_REAL_CASE_TIMEOUT_MS`.

## Running the cases on a person's own logins

`node e2e/real.mjs --logins` runs the same ready cases on the harness accounts
already signed in under the person's home instead of on API keys: Claude Code's
`~/.claude`, Codex's `~/.codex`, and oh-my-pi's `~/.omp/agent`, with the
provider and model each login uses. The binaries come from
`GREMLET_REAL_BIN_DIR` when it is set and from `PATH` otherwise, so a Mac needs
only the harnesses it already has installed; the Linux sandbox helpers the
pinned install ships are not required. Each case still runs in a fresh `HOME`,
so it reads the login where it lives and writes nothing to the person's own
configuration. The scheduled job passes no flag and is unchanged.

`GREMLET_REAL_CASE_TIMEOUT_MS` applies to this mode too: the contract suite on a
real harness needs several minutes.

## Promoting a case

1. Add `e2e/real-cases/<acceptance-id>.mjs` (for example, `US-15.8.mjs`) with the
   tests for that ID. Use the production adapter and assert actual outcomes;
   a stub, spike, skipped test, or empty selection must not exit successfully.
2. Clear that real entry's `waitsFor` in `acceptance.json` in the same change
   that makes the production test runnable. The runner fails if a ready ID
   has no entrypoint. Blocked entries never run, even if their file exists.
3. Add any required build and service setup to the workflow **before** its
   secret-bearing run step. Use only synthetic fixtures, explicit limits on
   model turns, and no automatic test retries or model fallbacks.

The runner invokes each ready entrypoint once per harness with Node, from the
repository root. It passes:

- `GREMLET_REAL_ID`, the acceptance ID.
- `GREMLET_REAL_HARNESS` (`claude`, `codex`, or `omp`) and
  `GREMLET_REAL_HARNESS_PATH`, the absolute path to the installed binary.
- `GREMLET_REAL_MODEL` and, when applicable, `GREMLET_REAL_EFFORT`; use them
  for the test's model calls, including subagents where supported.
- A fresh, private `HOME` and `TMPDIR`. Keep per-case state there and stop
  all child processes before exiting. Use the designated API-key environment
  variable, not a subscription login or a key on the command line. Pass only
  the necessary credential to the adapter; exclude it from model-visible
  tools and workspace files.

For `US-15.8`, build the production adapter's `contract` target before the
secret-bearing step, then run its test binary, not the workspace's stub
contract target. The runner sets `GREMLET_CONTRACT_HARNESS`
to `claude-code`, `codex`, or `omp` and omits `CI` because either a set `CI`
or a mismatched selector makes the current suite return success without
executing. Verify that the target is selected (e.g., with
`gremlet_harness::suite::selected` on that target) and require a nonempty
suite before accepting its result: `US-15.8.mjs` counts the tests the binary lists and
accepts only a run in which that many passed and none failed, was ignored, or was filtered out.
`GREMLET_REAL_HARNESS=stub` runs the same check on the stub target's binary, with no key. Configure the target with the supplied
binary, model, and API-key fixture; don't use the README's local signed-in
account example.

Exit zero only after the assertions pass for that harness; use nonzero for
errors and timeouts.

The cases that drive a platform do it through `e2e/real-run.mjs`. Each runs
`node e2e/real-run.mjs prove <scenario>`, which creates one instance under the
case's private `TMPDIR`, pairs a worker there, runs the scenario's issue, and
prints one `RESULT` line of facts; the case holds the judgment in an exported
pure function next to it, with its own `node --test` file. The credential is the
key the runner passes, set as the organization's key for the harness; the
runner's own login path applies only when it runs by hand. A harness that does
not compact at the pinned model and effort, which is what the compaction spike
recorded for Codex, is reported by `US-20.7` as a recorded absence: that
entrypoint exits zero and prints `Recorded absence ...`, while the nightly log
shows only `Passed`. The runner caps each entrypoint at two minutes and drops
its stdout and stderr. Do not publish traces, screenshots, harness output,
or transcripts as artifacts. The job reports only case IDs, harness names,
and pass/fail or skip status.

## Pins and credentials

| Harness     | CLI     | Model                           | API secret          |
| ----------- | ------- | ------------------------------- | ------------------- |
| Claude Code | 2.1.286 | `claude-haiku-4-5-20251001`     | `ANTHROPIC_API_KEY` |
| Codex CLI   | 0.172.0 | `gpt-6-luna`, low effort        | `OPENAI_API_KEY`    |
| oh-my-pi    | 19.2.1  | `openai/gpt-6-luna`, low effort | `OPENAI_API_KEY`    |

Claude Code's pin predates [first-party Haiku 5.5 support](https://code.claude.com/docs/en/model-config).
The provider [lists the Haiku 4.5 ID](https://platform.claude.com/docs/en/models/haiku-5-5/migration-guide).
The [pinned Codex catalog](https://github.com/openai/codex/blob/rust-v0.172.0/codex-rs/models-manager/models.json)
lists Luna with API support. Its cheaper model can still fail a behavioral
assertion; failures must remain visible rather than switching models. The
[pinned oh-my-pi catalog](https://github.com/can1357/oh-my-pi/blob/v19.2.1/packages/catalog/src/models.json)
lists Luna for the direct [OpenAI API](https://developers.openai.com/api/docs/models/gpt-6-luna). The nightly
uses API keys only; subscription checks stay manual. Use test-only provider
projects with a monthly spending cap. The workflow tests for key presence,
not validity. For Codex app-server, the production adapter uses its API-key
login protocol rather than relying on `CODEX_API_KEY`.

The installer takes a fresh absolute `GREMLET_REAL_BIN_DIR` on Linux x64 and
verifies release asset checksums before it installs, including Just 1.59.0
for the shared `just e2e-real` recipe. The workflow uses Ubuntu
22.04 so Codex's bundled bubblewrap can use unprivileged namespaces without
relaxing the Ubuntu 24.04 AppArmor policy. The scheduled run scope does not
extend to manually starting the workflow.

Use `node e2e/real.mjs --plan` to validate the registry and entrypoint presence
without checking credentials, installing binaries, or starting any tests.
