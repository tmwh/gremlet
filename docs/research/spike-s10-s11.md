# Spike S10 and S11: path-triggered rules and native instruction files

Date: 2026-11-30. Architecture section 20.13 defines the tests, and section 20.6 holds the table they correct. The code is in [`spikes/harness`](../../spikes/harness): `crates/core/src/context.rs` holds both tests, the glob matcher, the watcher (fallback b), and the hook body that `spike-shim context-hook` runs. Each adapter switches its delivery from `RunCx.context`, and the default leaves S1 to S8 unchanged. Every result below comes from a live run of the pinned harness (Claude Code 2.1.286, Codex CLI 0.172.0, oh-my-pi 19.2.1) on the owner's subscription accounts, on the smallest model the adapter picks: Haiku 5.5, gpt-6-luna, and openai-codex/gpt-6-luna for oh-my-pi. Mock runs are marked as such. Per-run verdicts, checks, and event logs are in `spikes/harness/results/a/<harness>/`, which is gitignored and stays on the owner's Mac.

Run them with `spike-<harness> test s10` (which expands to `s10-native s10-steer`; a case list such as `s10-native:2,3` narrows a run) and `spike-<harness> test s11` (`s11-main s11-sub s11-home`, plus `s11-subnoclaude` for Claude Code). `scripts/s10-s11-mock.sh` runs Claude Code against `scripts/mock_ctx.py`, a scripted Anthropic API that plays an ideal model and logs every request, so the plumbing can be checked without model turns.

## 1. What changes the design

1. **All three harnesses deliver path triggers natively, on reads, on writes, and on shell commands.** Section 20.6 lists a native mechanism as unverified for Claude Code and oh-my-pi and as unknown for Codex. In fact each one passes S10.2, S10.3, and S10.6 natively, and the watcher becomes a fallback that no adapter needs.
2. **Codex hooks can add context.** A session-layer `PreToolUse` hook on `^(Bash|apply_patch)$` whose command returns additional context puts the rule into the next request. Codex reads files through its shell, so the hook has to look at the words of the command, not only at file-tool paths. The 20.6 cell "native: none known" and C-1 for Codex are wrong.
3. **oh-my-pi's time-travelling stream rules deliver the rule before the result.** On a match, oh-my-pi interrupts the touching call, discards that call and its result from the context, and gives the model the rule in their place, so the model repeats the call with the rule in view. This is the only *native before* result.
4. **oh-my-pi's `--no-rules` also drops the rules Gremlet passes with `-e`**, according to omp's source at v19.2.1 (`main.ts` sets `options.rules = []` when the flag is set). That makes hidden native files and native path triggers mutually exclusive on oh-my-pi. This was read in the source, not run. `--no-rules` is needed for hiding, because oh-my-pi reads `.cursor/rules` and `.github/copilot-instructions.md` as rules (S11.4 below).
5. **Claude Code's adapter already hides native files.** `--setting-sources user`, which the adapter has passed since S1, keeps out `CLAUDE.md`, `.claude/rules`, and ancestor files by itself. `claudeMdExcludes: ["**"]` does the same on its own. In the mock, a canary leaked only with both turned off. `omitClaudeMd` on a subagent also drops `AGENTS.md`, which settles the open question in 20.6 and C-4.
6. **The watcher cannot serve Codex.** Codex has no file-read tool and often writes through its shell, so the lead's file tools rarely name the file, and the watcher by design ignores shell commands. Codex's S10-steer fails for that reason. The native hook covers both cases.
7. **Hook-based triggers reach subagents differently.** On Claude Code and oh-my-pi the rule reached the subagent that read the file and not the lead. On Codex it reached neither, because the session-layer hook did not fire inside the spawned child.

## 2. Results per harness

Vocabulary as in 20.13. "With" means the rule arrived in the same model request as the touching call's result. "Before" means the model saw the rule before it saw that result.

### S10: path-triggered loading

| Case | Claude Code | Codex CLI | oh-my-pi |
| - | - | - | - |
| Native mechanism | `PreToolUse` hook in a per-run `--settings` file, matching `Read\|Write\|Edit\|MultiEdit\|NotebookEdit\|Glob\|Grep\|Bash`, returning `additionalContext` | Session-layer `hooks.PreToolUse` on `^(Bash\|apply_patch)$` with `bypass_hook_trust = true`, returning additional context | Two TTSR rules per trigger in `<run>/ext/rules/`: one scoped `tool:read/write/edit(<glob>)` and `(**/<glob>)` with a catch-all condition; one scoped `tool:bash` with the glob's literal prefix as its condition |
| S10.1 nothing under `src/beta` | pass | pass | pass |
| S10.2 read | pass, with | pass, with (shell `cat`) | pass, before |
| S10.3 write | pass, with | pass, with | pass, before (the interrupted write was redone through the shell) |
| S10.4 once per session, resume included | pass (fired once over 4 touches and 2 processes) | pass | pass (5 touches, 2 processes) |
| S10.5 subagent reads | subagent only | reaches neither | subagent only |
| S10.6 shell `cat` | rule loaded (with); the model answered NONE | rule loaded and quoted | rule loaded (before); quoted in one run, NONE in the other |
| **Native result** | **native after** | **native after** (lead only) | **native before** |
| Fallback steer (watcher) | pass on reads and writes | fail: the model read nothing in S10.2 and wrote through the shell in S10.3, so no file tool named the path | pass on reads; writes passed on the second run (the first time the model ignored the steer) |

Notes:

- The hook keeps its "delivered" state in the session's meta directory, keyed by trigger and agent, so a rule fires once per session and agent, and once more for a subagent. Section 20.6 already wants once per session.
- On oh-my-pi, the file rule and the shell rule are separate TTSR rules. A session that touches a file through both a file tool and the shell gets the text twice. S10.4 touched the file only through `read`, so it did not show this. One rule with both scopes cannot express it: for `edit` and `write` the condition is matched against the new content, not the path.
- A rule that arrives is not always followed: on S10.6 two models saw the rule and still answered NONE. That is a model result, not a delivery failure, and 20.13 records S10.6 rather than failing it.
- Claude Code's S10.5 first hung: a foreground subagent's `task_notification` did not end the run. The adapter now removes the task from its background set on that notification. The case passed after the fix.

Proposed `context_path_trigger`: Claude Code `native_after`, Codex CLI `native_after` (the lead only; a subagent gets the conditional index line, as C-3 already plans), oh-my-pi `native_before` when native files are admitted. With `native_files_hide` in force, oh-my-pi falls back to `steer` (item 4).

### S11: native instruction files kept out of a checkout

| Case | Claude Code | Codex CLI | oh-my-pi |
| - | - | - | - |
| Session switch | `--setting-sources user` plus `claudeMdExcludes: ["**"]` in the per-run settings | `project_doc_max_bytes = 0` in the session config | `--no-context-files --no-rules` |
| S11.1 no A-F; G present | pass | pass | pass |
| S11.2 C stays out after reading `sub/z.txt` | pass | pass | pass |
| S11.3 subagent: no A-F, own H present, no G | pass | pass for A-F and H; G also reached the subagent (Codex forks the lead's history into the child) | pass |
| S11.5 toolset listed and callable; appended text present | pass | pass | pass |
| S11.7 resume in a new process | pass | pass | pass |
| S11.4 per subagent | pass: the lead was admitted with `--setting-sources user,project,local` and saw B and D; the subagent with `omitClaudeMd` saw none. Without a `CLAUDE.md` (`s11-subnoclaude`) the lead saw A and D, and the subagent saw none, so `omitClaudeMd` drops `AGENTS.md` too. | not verified: the lead saw A, but in two runs gpt-6-luna answered for itself and never spawned g-scout. The role file carries `project_doc_max_bytes = 0`, so whether Codex honours that key per role remains open. | not possible: no per-subagent switch. Admitted, the lead saw E and F and not A or B. The subagent saw F. |
| S11.6 checkout under the member's home, canaries I and J in an ancestor | pass, none loaded | pass, none loaded | pass, none loaded |
| **Result** | **hidden for the session, hidden per subagent** | **hidden for the session** | **hidden for the session** |

Proposed `native_files_hide`: Claude Code `per_subagent`, Codex CLI `session`, oh-my-pi `session`.

Two things surprised. First, the admitted oh-my-pi lead loaded `.cursor/rules/r.mdc` and `.github/copilot-instructions.md` but not the root `AGENTS.md` or `CLAUDE.md` of a checkout under `/tmp`. That needs a look before the compiler relies on oh-my-pi admitting `AGENTS.md` (section 20.8). Second, Codex copies the lead's conversation into a spawned child, so the lead's always text G reaches the subagent unless the role is spawned without history.

Mock (Claude Code only, `results/mock/claude/`): S10 native and steer and S11 pass. With `--setting-sources user,project,local` and the excludes on, S11 passes. With the excludes off and sources `user`, it passes. With both off, B, D, and the ancestor J leak.

## 3. Corrections to section 20.6 and 20.14

- Trigger on paths, Codex CLI: native via a session-layer `PreToolUse` hook on `Bash` and `apply_patch`, delivered after the touch, for the lead only.
- Trigger on paths, Claude Code: the hook is verified (native after) on file tools and on `Bash`.
- Trigger on paths, oh-my-pi: TTSR rules from the `-e` directory are verified (native before), including the shell through a `tool:bash` rule. They are unavailable when `--no-rules` is set.
- Native files hidden, Claude Code: `claudeMdExcludes` and `--setting-sources user` are verified, each on its own. `omitClaudeMd` drops `AGENTS.md` too.
- Native files hidden, Codex: `project_doc_max_bytes = 0` is verified for the session. The per-role key is unverified (see S11.4).
- Native files hidden, oh-my-pi: verified. `--no-rules` is required, because oh-my-pi reads other tools' rule files.
- C-1 shrinks to nothing on the three harnesses. C-2 applies only where the watcher is used. C-3 holds for Codex and the watcher. C-4: Claude Code is resolved, and Codex stays as written until S11.4 runs.

## 4. Cost

| Harness | Prompts | Model requests | Input / cached / output tokens | Reported cost |
| - | - | - | - | - |
| Claude Code | 22 | 40 | 176k / 1.10M / 12.5k | $0.48 |
| Codex CLI | 19 | 46 | 247k / 615k / 1.4k | not reported (subscription) |
| oh-my-pi | 31 | 79 | 179k / 578k / 2.0k | $0.025 |

The table sums every S10 and S11 live run, the probes, and the reruns. The S1 smoke after the adapter changes passed on all three harnesses.

## 5. Not verified

- Codex S11.4: the model never called the subagent (two runs).
- oh-my-pi with both hiding and TTSR rules: the conflict comes from the source and was not run.
- Why oh-my-pi admitted E and F but not A or B in a checkout under `/tmp`.
- ACP (fallback b with the next prompt, S11.1-S11.3): not run.
- Machine B (Linux): S10 and S11 ran on machine A only.
