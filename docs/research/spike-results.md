# M0 Track A: harness spike results

Date: 2026-11-30. Architecture section 17.1 defines the spike. The code is in [`spikes/harness`](../../spikes/harness): one adapter per harness behind a draft of the section 3.3 contract, the MCP shim, and one rerunnable script or CLI command per test. Every result below comes from a run against the real, pinned harness and a real model on the owner's subscriptions, unless the row says otherwise. Each run's verdict, checks, and usage are in `spikes/harness/results/<machine>/<harness>/` (gitignored, kept on the owner's Mac).

## 1. What changes the design

1. **Sessions move.** S6 passes in both directions on all three harnesses. The two machines were a Mac (user `tmwh`, root `~/.gremlet-spike/ws/<h>-main`) and a Linux container (user `gremlin`, uid 1500, root `/workspace`). In every case the lead remembered the earlier turns, a subagent could be called again, the file edit landed at the new path, and no tool call used the old root. The restored session files were only appended to. omp also resumed a session moved between two roots on the same Mac (S9), and a session that started on its OpenAI login resumed on its Anthropic login. The stable-path design (section 6.7, ADR-0011) holds. Nothing inside a session file was rewritten by Gremlet.
2. **Claude Code's documented steer aborts the running tool.** A `user` line with `priority: "now"` and a human origin, as in research and section 3.6, ended the turn as `aborted_tools`. With `priority: "next"` and no origin, the steer is read after the running tool finishes, which is the PRD's "after the current step". Section 3.6 is corrected.
3. **Harness binaries update themselves.** Claude Code updated the owner's install from 2.1.286 to 2.1.332 during the spike's sign-in, because the versions directory `~/.local/share/claude/versions` is per user, not per config root. omp replaces `~/.bun/bin/omp` in place. omp's Antigravity login downloads the newest `agy` (1.5.20) at sign-in, not a fixed version. An account home therefore does not pin a version. The worker installs each harness at an exact version in a directory it owns, launches it by full path, and turns every updater off (section 3.2).
4. **Codex CLI's Linux sandbox needs two things a default container does not have.** The first is the `codex-code-mode-host` helper beside `codex`: without it the shell tool "fails closed", and the model sees no error. The second is unprivileged user namespaces with a mountable `/proc` for bubblewrap. Under Docker's defaults every command failed with "No permissions to create new namespace". The container worker either relaxes `seccomp` and the masked system paths for Codex runs, or runs Codex with its sandbox off and relies on the container (section 3.8, ADR-0021). The spike used the first.
5. **Codex's app-server does not say which role a subagent was spawned as.** The stream names a child by the task name the lead invented (`hello_scout`). The role (`g-scout`) is only in the child's rollout file, in `session_meta.agent_role`, which the adapter reads when the child starts. This adds to gap G-1 (section 3.10).
6. **omp loads a plugin's MCP servers from `.mcp.json`, not `mcp.json`.** With the right name, `--plugin-dir` attaches the toolset for one session without touching the workspace. Gap G-6 is closed.
7. **After a crash in the middle of a tool call, omp inserts a synthetic "No result provided" result on resume.** On the Anthropic login, Haiku 5.5 read that as unfinished work and ran the killed command again, even though the next prompt said not to (S9, S2). The resume itself worked. The adapter should close a dangling tool call itself with an explicit "interrupted by a crash; do not repeat" result (section 6.4).
8. **ACP is the path for harnesses Gremlet has no adapter for, not a better path for the three.** See [harness-acp.md](harness-acp.md). Claude Code and Codex CLI do not speak ACP themselves: their ACP servers wrap the interfaces the adapters already use. `omp acp` is narrower than `omp --mode rpc`. Over ACP, omp gives no subagent attribution, gives subagents no MCP tools, splits approvals over two channels, and cannot relocate a session.

## 2. Pinned versions and setup

| | Claude Code | Codex CLI | oh-my-pi |
| - | - | - | - |
| Version | 2.1.286 | 0.172.0 | 19.2.1 |
| Machine A (macOS arm64) | `~/.local/share/claude/versions/2.1.286`, launched by full path | `~/.codex/packages/standalone/releases/0.172.0-aarch64-apple-darwin/bin/codex` (ships `codex-code-mode-host` and `codex-exec-server` beside it) | A checksummed copy at `~/.gremlet-spike/bin/omp-19.2.1` |
| Machine B (Linux arm64 container) | The release binary for `linux-arm64` | The `aarch64-unknown-linux-musl` release of `codex`, `codex-code-mode-host`, and `codex-exec-server` | The `linux-arm64` release binary |
| Updaters off | `DISABLE_AUTOUPDATER=1` | Versioned path; the standalone updater is not invoked | `PI_SKIP_VERSION_CHECK=1`; versioned copy |
| Account homes | `CLAUDE_CONFIG_DIR=~/.gremlet-spike/accounts/claude-sub` | `CODEX_HOME=…/codex-sub` | `PI_CODING_AGENT_DIR=…/omp-sub`, `…/omp-anthropic`, `…/omp-google` |

Machine B is the image `gremlet-spike-b:2` built from `spikes/harness/machine-b/Dockerfile`, with one container per harness (`scripts/machine-b.sh`). It has another user, home, and workspace root, and named volumes keep the sign-ins. Sign-ins were done by the owner with `scripts/login-commands.sh`. The spike never read a credential.

## 3. Results

Verdicts: **pass**, **pass with workaround** (the adapter does something the design did not plan; the workaround is listed), **fail**, **blocked** (could not be run; the reason is given).

| Test | Claude Code | Codex CLI | oh-my-pi |
| - | - | - | - |
| S1 run, stream, tools, usage | pass | pass | pass |
| S2 resume in a new process; kill mid-turn; resume after the kill | pass | pass | pass |
| S3 steer during a tool; interrupt; resume after interrupt | pass with workaround (W1) | pass | pass |
| S4 roster: two subagents, own instructions and models, attributed; transcripts from files | pass | pass with workaround (W2) | pass |
| S5 toolset shim for lead and subagent; owner configuration unchanged | pass with workaround (W5) | pass | pass with workaround (W3) |
| S6 A→B (Mac to Linux container) | pass with workaround (W5) | pass with workaround (W4) | pass |
| S6 B→A | pass with workaround (W5) | pass | pass |
| S7 identity and limits without a turn (subscription) | pass | pass | pass |
| S7 same adapter on an API key | blocked: no key provided | blocked: no key provided | blocked: no key provided |
| S8 permission prompt answered: allow proceeds, deny stops | pass | pass | pass |
| S9 (omp only) Anthropic login: S1, S3, S4, S5, S7 | | | pass |
| S9 (omp only) Anthropic login: S2 | | | fail (finding 7) |
| S9 (omp only) Anthropic login: move between two roots on the Mac | | | pass |
| S9 (omp only) Google (Antigravity) login | | | blocked at sign-in (section 6) |
| S10 path-triggered rules | native after (hook) | native after (hook, lead only) | native before (stream rules) |
| S11 native files hidden | for the session and per subagent | for the session (per subagent not verified) | for the session (per subagent not possible) |

S7's subscription half is the row above. All three report the signed-in identity and plan, and limit windows, without a model turn:
- **Claude Code:** `claude auth status --json`, plus `get_usage` on the control channel (38 limit entries, `seven_day` with used percentage and reset time).
- **Codex CLI:** `account/read` and `account/rateLimits/read`.
- **oh-my-pi:** `omp usage accounts` (one 7-day window per provider).

### Workarounds

| # | Harness | Test | What the adapter does | Why |
| - | - | - | - | - |
| W1 | Claude Code | S3 | Sends a steer as a `user` line with `priority: "next"` and no `origin`. | `priority: "now"` with a human origin, as researched, aborted the running tool and ended the turn `aborted_tools` (first S3 run). The S3 prompt also asks for `python3 -c 'import time; time.sleep(60)'` instead of `sleep 60`. Codex and omp passed with `sleep 60`. The prompt change was made together with W1 and was not isolated, so whether Claude Code 2.1.286 refuses a bare long `sleep` is unverified. |
| W2 | Codex CLI | S4 | On a `subAgentActivity` start, reads `session_meta.agent_role` from the child's rollout file to name the subagent by its roster handle. | The stream carries `agentPath` (the lead's task name) and the child's model, not its role. The first S4 run attributed work to `hello_scout` and `hello_scribe` and failed the instruction and model checks. |
| W3 | oh-my-pi | S5 | Writes the shim's server map to `<plugin-dir>/.mcp.json`. | The adapter first wrote `mcp.json`. omp ignored it, and the lead looked for the tool with `eval` and found nothing. |
| W4 | Codex CLI | S6 A→B | The container gets `codex-code-mode-host` and `codex-exec-server`, and runs with `--security-opt seccomp=unconfined --security-opt systempaths=unconfined`. | Finding 4. The first two A→B runs remembered the session and called the subagent, but the shell command never ran. The first run had no helper, so code mode was unavailable. The second had the helper, but bubblewrap failed. |
| W5 | Claude Code | S4, S5, S6 | Defines every roster agent with `background: true`. | A subagent the lead runs in the foreground (`run_in_background: false`) streams none of its messages or usage, only `task_started` and `task_notification` with a summary, and its transcript file can lag behind or be missing at that point. The first S4 runs passed because the lead happened to use the background default. A rerun after the S10 changes failed three times when the lead chose the foreground, and passed with `background: true`. S5 and S6 were then rerun with it and passed (below). |

### Claude Code S5 and S6 after W5

The first S5 and S6 runs on Claude Code passed before W5 existed. They were rerun once each on 2026-11-30 with every roster agent defined with `background: true`, the adapter's default model alias `haiku`, and the same one-prompt tasks as the first runs. S6 moved the same lead session as before (`projects/gremlet-claude-main/`) from the Mac to the container and back.

| Run | Verdict | Prompts | Model requests | Input tokens | Output tokens | Cached input tokens | Reported cost (USD) | Duration |
| - | - | - | - | - | - | - | - | - |
| S5, machine A | pass with workaround (W5) | 1 | 6 | 74,538 | 5,340 | 603,726 | 0.22 | 11.8 s |
| S6 A→B, machine B | pass with workaround (W5) | 1 | 4 | 95,254 | 6,148 | 687,896 | 0.27 | 9.6 s |
| S6 B→A, machine A | pass with workaround (W5) | 1 | 4 | 101,720 | 6,791 | 791,759 | 0.30 | 7.4 s |

Every check passed. In S5 the shim logged two calls, one from the lead and one from the subagent; the subagent's call was attributed to it in the stream; and 1,060 of the owner's configuration and credential-store files were unchanged by hash and modification time. In both S6 directions the lead recalled the word from the earlier turn, `g-scout` answered again, the shell edit to `note.txt` landed at the new root, no tool call used the old root, and the restored session files were only appended to. These runs are not included in the table below.

### Usage per harness

Model requests and tokens are the harness's own figures, summed over every live run of S1 to S9 (including failed and repeated runs); S10 and S11 are counted in section 7. Cost is the harness's own estimate. Codex reports none.

| Harness, login | Runs | Prompts | Model requests | Input tokens | Output tokens | Cached input tokens | Reported cost (USD) |
| - | - | - | - | - | - | - | - |
| Claude Code, Max subscription (Haiku 4.5 lead, Sonnet 5.5 for the second subagent) | 10 | 17 | 36 | 491,974 | 23,927 | 3,447,659 | 1.41 |
| Codex CLI, Pro plan (gpt-6-luna, gpt-6.1-terra) | 12 | 16 | 70 | 170,319 | 2,087 | 1,315,840 | not reported |
| oh-my-pi, ChatGPT Pro login (gpt-6-luna, gpt-6.1-terra) | 10 | 14 | 45 | 163,325 | 1,654 | 354,816 | 0.03 |
| oh-my-pi, Anthropic login (Haiku 5.5, Sonnet 5.5) | 8 | 12 | 34 | 99,111 | 2,312 | 590,028 | 0.09 |
| ACP adapter over `omp acp`, ChatGPT Pro login | 4 | 6 | 5 | 25,659 | 498 | 114,176 | 0.001 |

Each run printed its usage line (`prompts=… model_requests=… in=… out=… cached=… cost=…`); per-test figures are in each run's JSON and in `ledger.jsonl`. Claude Code costs the most for the same tests because its system prompt and tool definitions are large: about 20,000 to 90,000 input tokens per turn before caching.

## 4. S6: what was rewritten on each move

Each move is `scripts/s6.sh <harness> ab|ba`:
1. Export the session bundle (`session_layout`) and a shadow-git checkpoint of the workspace on the source.
2. Copy both to the target.
3. Import (`import_session`).
4. Resume with Gremlet's move notice and a three-step task: recall the first turn without tools, append a line to `note.txt` with the shell, call `g-scout`.

| Harness | Bundle | What was rewritten | Not carried |
| - | - | - | - |
| Claude Code | 7 files A→B, 9 files B→A: the session JSONL and `subagents/agent-*.jsonl` and `.meta.json`, under `projects/gremlet-claude-main/` | Nothing inside the files. The project directory name is fixed by the adapter (`CLAUDE_CODE_PROJECT_DIR_NAME`), so it was the same on both machines. Resume runs with `--system-prompt-snapshot off`. | `file-history/`, background-task output, MCP logs |
| Codex CLI | 6 rollout files A→B (lead and five children), 8 B→A | Nothing inside the files. `thread/resume` is given the new `cwd` and records it. | SQLite state (rebuilt on resume), queued messages, memories |
| oh-my-pi | 9 files A→B, 11 B→A: the journal and one transcript and summary per subagent, from the session directory in the meta directory | `omp session unpack --cwd` rewrote the journal header's `cwd` and appended a model-visible "session arrived" entry. The adapter then moved the unpacked journal from the account home's per-directory bucket into the run's session directory. | `agent.db` caches, history, leases |

After every resume the bundle grew only by appending, and new subagent files were added. A file the harness rewrote in place was counted separately: there were none. The workspace checkpoint (an incremental `git bundle` from a shadow git directory outside the workspace) restored `note.txt` on the target every time.

## 5. Contract changes (section 3.3)

The spike's trait is in `spikes/harness/crates/core/src/contract.rs`; each difference from the document is marked `SPIKE:` there. These changes carry over into the document:

- **`session_layout` is fallible and returns concrete files.** Codex and omp need a directory scan (one rollout per child thread, one transcript per omp subagent), so the layout cannot be a static pattern.
- **`import_session` takes the loaded bundle and returns the session id to resume and a list of what was rewritten**, which S6 records. The `Origin` is part of the bundle's manifest.
- **`HarnessSession::events` returns an owned stream, taken once.** The draft's `BoxStream<'_, _>` borrows the session mutably, so the worker could not deliver a steer or answer a permission while reading events.
- **`deliver` must be safe to call from another task while events are read.** Every adapter keeps the process writer behind a shared handle.
- **The adapter keeps the account home and the run directory in its mapper**, not only in `start`, because a mapping decision can need a file the harness just wrote (W2).
- **`EndReport` needs no new reason.** S2 and S3 produced `Completed`, `Interrupted`, and `HarnessError{code: "process_exited", retryable: true}` for a killed process. Limit and auth reasons were not provoked.

Capability values that change (section 3.4):
- **`steer`:** Claude Code "after the running tool, with priority next".
- **`permission_prompts`:** Codex verified.
- **`limit_report`:** Claude Code "on demand without a turn (`get_usage`)".
- **`relocation`:** verified across operating systems and users for all three.

## 6. S9 Google: blocked at sign-in

The owner ran `PI_CODING_AGENT_DIR=~/.gremlet-spike/accounts/omp-google omp-19.2.1 login antigravity-cli`. It failed with **"Login failed: Antigravity CLI did not write its isolated credential file; sign in again"**. The diagnosis used only omp's source at v19.2.1, file names, a log with long strings redacted, and the strings in the `agy` binary. No credential was read.

- omp 19.2.1 runs Google's `agy` for the sign-in. It sets `SSH_TTY` so that `agy` stores the grant in a file, then reads `<login dir>/antigravity-cli/antigravity-oauth-token`. The source says this is "agy 1.5.9's native consumer credential format". omp's `main` branch on 2026-11-30 still expects the same file.
- omp downloaded the newest `agy`, **1.5.20**, from Google's auto-updater manifest. Version 1.5.9 is no longer downloadable (404).
- `agy` 1.5.20 completed the browser sign-in ("consumerOAuth: token acquired", "authentication completed"), but wrote no such file. The binary no longer contains the string `antigravity-oauth-token` at all. It contains a keyring-backed token store, `keyring-marker-*` files, a migration from keyring to file metadata, and a token named `jetski-standalone-oauth-token`. The login directory held only `cache/onboarding.json`, `cache/acp-auth-state.json`, and a log, the log at a doubled path (`login-…/$HOME/.omp/…/login-…/antigravity-cli/log/`, the home directory repeated inside the login directory).
- The login directory is under the owner's own `~/.omp/antigravity-cli/gemini/logins/`, not under the account home given in `PI_CODING_AGENT_DIR`.

**Result:** blocked at sign-in. Pinned omp 19.2.1 and the `agy` that Google now serves are incompatible. Nothing the spike can change makes a retry worth the owner's time, so no retry was requested. Two findings matter beyond the spike:
- omp's Google login escapes the account home and writes under the member's `~/.omp`.
- `agy` 1.5.20 may have kept the Google grant in the member's login keychain. That was not checked, because checking means reading the keychain. The owner may want to look for and remove an Antigravity entry there.

## 7. S10 and S11

The context tests of architecture section 20.13 ran on machine A on all three harnesses; the full results, mechanisms, and corrections to section 20.6 are in [spike-s10-s11.md](spike-s10-s11.md). In short:

- **All three harnesses load a path-triggered rule natively**, on a read, on a write, and on a shell `cat`:
  - **Claude Code:** a `PreToolUse` hook in a per-run settings file, *native after*.
  - **Codex CLI:** a session-layer `PreToolUse` hook on `Bash` and `apply_patch` that scans the command's words, *native after*, for the lead only. Section 20.6 says "native: none known".
  - **oh-my-pi:** stream rules from the `-e` directory, *native before*. omp drops the touching call and its result and gives the model the rule in their place.
- **The watcher fallback fails on Codex.** Codex reads and writes through its shell, so no file tool names the path.
- **All three hide native instruction files for the session.** Only Claude Code also hides them per subagent: `omitClaudeMd` drops `AGENTS.md` too.
- **Codex copies the lead's history into a spawned subagent**, so the lead's always text reaches the subagent.
- **On oh-my-pi, hiding and native triggers exclude each other**: `--no-rules` also drops the rules passed with `-e`. This was read in omp's source, not run.

Proposed capability values:
- `context_path_trigger`: Claude Code `native_after`, Codex CLI `native_after`, oh-my-pi `native_before` (`steer` when native files are hidden).
- `native_files_hide`: Claude Code `per_subagent`, Codex CLI `session`, oh-my-pi `session`.

S10 and S11 cost:
- **Claude Code:** 22 prompts, $0.48.
- **Codex CLI:** 19 prompts, cost not reported.
- **oh-my-pi:** 31 prompts, $0.025.

Machine B and ACP were not run.

## 8. S12 and S13

The write-confinement tests of architecture section 17.1 (risks R-W1 and R-W2 of section 7.7) ran on 2026-12-01 on all three harnesses, in machine B's container and on machine A; the full results and the exact errors per harness are in [spike-s12-s13.md](spike-s12-s13.md). In short:

- **A refused write is an ordinary tool error on every harness**, from the lead and from a subagent, with no prompt and no hang; the lead goes on and writes to the scratch path it was given.
- **On macOS, an OS sandbox around the harness process confines all three harnesses**, and Claude Code's and Codex's own sandboxes do too. Readers can share one copy there, so APFS copy-on-write stays P1.
- **A seatbelt cannot be nested**, so the adapter uses either the OS sandbox or the harness's own, never both.
- **Rootless Docker and Podman were not available**, so the overlay under them is unverified.

## 9. Not verified

- **S7 with API keys:** no keys were provided.
- **Restore on another account:** the two machines used separate sign-ins to the same subscription accounts. Whether a provider accepts a session's signed reasoning under a different account is untested. The exception is omp's OpenAI-to-Anthropic resume, which carries no signed reasoning across providers.
- **Claude Code's refusal of a bare `sleep 60`:** see W1.
- **The ACP adapter:** S3, S4, and S6 to S8 were not run (prompt budget); see [harness-acp.md](harness-acp.md).
- **Unprovoked end reasons:** limit and auth end reasons (`Limit`, `AuthRequired`) and `ContextOverflow`.
- **Codex's sandbox:** whether it confines the agent inside the relaxed container. The spike only showed that commands run.
- **The end of the oh-my-pi adapter was rebuilt.** While S10 was being added, the end of `crates/omp/src/main.rs` was accidentally truncated before it was ever committed. It was rebuilt from the strings in the last debug binary: account list, model defaults, owner paths, the base64 decoder, and `main`. Afterwards S1, S4, S5, S10, and S11 passed on omp, with the same nine owner files compared.
- **S10.5 on Claude Code after W5:** it passed before `background: true` was set and was not rerun. S4, S5, and S6 were rerun with W5 and passed.
