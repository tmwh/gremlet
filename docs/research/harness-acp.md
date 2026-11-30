# ACP as a harness interface

| | |
| - | - |
| Date | 2026-11-30 |
| Specification read | Agent Client Protocol v1, schema v1.35.0 and Rust crate v1.22.0 (both released 2026-11-23), at agentclientprotocol.com (protocol/v1 pages, schema, RFD lifecycle page up to 2026-11-26) and the releases of github.com/agentclientprotocol/agent-client-protocol (the former zed-industries repository). ACP v2 (schema 2.0.0-beta.4) is in Preview and was read only for what differs. |
| Agent driven | oh-my-pi 19.2.1, `omp acp`, source at tag `v19.2.1` (`packages/coding-agent/src/modes/acp/`) |
| Spike code | `spikes/harness/crates/acp` (`spike-acp`), results in `spikes/harness/results/a/acp/` |
| Feeds | [Architecture](../architecture.md) sections 3 and 6; [capabilities](harness-capabilities.md) |

This document answers two questions: **how ACP maps onto the `HarnessAdapter` / `HarnessSession` contract** (architecture section 3.3), so that a generic ACP adapter can ship after the MVP without a contract change, and **whether any of the three MVP harnesses would be better driven through ACP** than through its own interface.

Evidence labels: **[V]** run on the machine with `spike-acp` · **[D]** ACP documentation or schema · **[S]** oh-my-pi source at `v19.2.1`, or an adapter's README or `package.json` on GitHub on 2026-11-30 · **[N]** not verified, with the reason.

## 1. Findings

1. **The contract fits ACP without a change.** One generic adapter drove `omp acp` through S1, S2, and the lead half of S5: start, resume in a new process, resume after a kill, deltas, tool calls paired with results, permission prompts answered, an MCP server injected per session, usage reported **[V]**. Everything ACP lacks lands in methods the contract already lets fail (`session_layout`, `import_session`, `backfill`) or in capability flags.
2. **ACP is richer than "editor chat" now.** Subagent child sessions (`subagent_update`, Completed 2026-11-20), session cost and context size (`usage_update`), `session/resume`, `session/close`, `session/list`, notices, compaction, and elicitation are all Completed in v1 **[D]**. Fork, auth status, end-turn token usage, and session status are still Draft **[D]**.
3. **What ACP still has no notion of** is what Gremlet needs beyond a chat: a roster the client defines, account and limit state, session export, and (in v1) steering. Those stay harness-specific.
4. **An agent's ACP can be narrower than its own interface.** `omp acp` does not expose subagent sessions, does not pass ACP-declared MCP servers to its subagents, and asks some approvals through `session/request_permission` and others through form elicitation **[V]**. A generic adapter gets only what the agent implements, and ACP lets an agent implement little.

## 2. Mapping onto the contract

| Contract | ACP | What `spike-acp` does | Evidence |
| - | - | - | - |
| `probe` | `initialize` returns `agentInfo.version`, `agentCapabilities`, `authMethods` | Spawns the agent with a scratch home, sends `initialize`, reads the version | [V] `spike-acp probe` → 19.2.1 |
| `account_status` | Nothing. The `auth/status` RFD is Draft; `initialize` only lists `authMethods` | Returns `signed_in: false` with a note that ACP cannot say | [D] |
| `login_command` | `authMethods` of type `terminal`: the client re-runs the agent command with the method's `args`/`env` in a terminal; type `agent` (the default): `authenticate` and the agent does it | Returns `omp login openai-codex` for the account home (harness-specific) | [D]; [S] omp advertises `agent` always and `terminal` only when the client sets `auth.terminal` |
| `start`, new session | `session/new { cwd, mcpServers, systemPrompt? }`, then `session/prompt` | `initialize`; `session/new` with the shim as a stdio MCP server named `gremlet`; model and effort through `session/set_config_option` (categories `model`, `thought_level`); `session/prompt` | [V] S1 |
| `start`, resume | `session/resume` (no replay; capability `sessionCapabilities.resume`) or `session/load` (replays history as `session/update`; capability `loadSession`) | `session/resume` when advertised; otherwise `session/load`, dropping the replay until its response | [V] S2 used `session/resume`; the `session/load` path [N] not run |
| Roster (`team.roster`) | No notion. The agent chooses its subagents, their model, tools, and directories; a child's configuration is only reported, read-only | Not expressible; the omp launch recipe writes roster files and passes `-e` (outside ACP) | [D] subagents page, "Configuration"; [V] S5: g-scout ran with its marker word |
| Lead instructions | `systemPrompt { mode: "append" }` on session setup, only if the agent advertises `sessionCapabilities.systemPrompt` (Completed 2026-11-06) | Sent when advertised; omp does not advertise it, so the omp recipe passes `--append-system-prompt` | [D]; [V] omp's `initialize` |
| Gremlet toolset (MCP) | `mcpServers` on `session/new`, `resume`, `load`; stdio is the baseline, HTTP and SSE by capability | Passed on every new and resumed session | [V] S5: the shim logged `tools/list` and the lead's `issue_comment` |
| `events`: text | `agent_message_chunk` (optional `messageId`) | A `Delta` per chunk; one `message` event per contiguous message, `final` for the last one before `end_turn` | [V] |
| `events`: reasoning | `agent_thought_chunk` | A reasoning `Delta` and a `reasoning` event | [N] omp sent none at effort `low` |
| `events`: tools | `tool_call` (`toolCallId`, `name` since 2026-09, `title`, `kind`, `rawInput`); `tool_call_update` (`status`, `content`, `rawOutput`) | `tool.call` on `tool_call`; `tool.result` on `completed` or `failed`; the item id is `toolCallId` | [V] S1: pairs match |
| `events`: plan, notices, compaction | `plan`, `plan_update`, `plan_removed`, `notice`, `compaction_update` | `raw` for plans, `notice` for notices | [D] |
| `events`: subagents | `subagent_update` announces a child session on the parent; the child's updates carry its own `sessionId`; `session_message` carries parent-to-child messages; the client opts in with `clientCapabilities.subagents` | Child id → `AgentRef::Subagent { native_ref, handle: title }`; `subagent.started` and `ended` from `state` | [D]; [N] omp sends none |
| `events`: usage | `usage_update { size, used, cost }`: context window and cumulative session cost including descendants (Completed). `PromptResponse.usage` (input, output, cached tokens per turn) is a Draft RFD | A `usage` event at the end of each turn from `PromptResponse.usage`; its cost is the difference of two `usage_update` costs | [V] tokens on every turn; cost only where a baseline was known (S1) |
| `Ended` | The `session/prompt` response's `stopReason`: `end_turn`, `max_tokens`, `max_turn_requests`, `refusal`, `cancelled`; JSON-RPC errors (`-32000` auth required) | `end_turn` → Completed, `cancelled` → Interrupted, errors classified by code and text; the process exiting → retryable `harness_error` | [V] S1, S2 |
| `deliver` (steer) | None in v1. `_session/steering` is an extension claude-agent-acp, codex-acp, and omp share (proposal `session/inject`, agent-client-protocol #1261, open), advertised as `_meta.steering.supported` | Uses `_session/steering` when advertised: `injected` → Accepted, anything else → NotRunning | [S]; [N] S3 not run |
| `interrupt` | `session/cancel` notification; the client answers pending permission requests `cancelled`; the prompt then returns `cancelled` | As specified | [D]; [N] S3 not run |
| `answer_permission` | `session/request_permission { toolCall, options[] }` → `{ outcome: selected, optionId }`; option kinds `allow_once`, `allow_always`, `reject_once`, `reject_always` | Allow → `allow_once`, deny → `reject_once`. Also maps omp's approval form elicitation (`Approve` / `Deny` choices) | [V] S1 (bash), S5 (MCP and `task`) |
| `session_layout`, `import_session` | No notion: a session is an id in a store the protocol does not describe | Return an error that says so | [D] |
| `backfill` | No files; the nearest thing is a `session/load` replay | Returns an error (a replay-based backfill was not built) | [D] |

### What `omp acp` 19.2.1 implements

- `initialize` answers `loadSession`, `sessionCapabilities { list, fork, resume, close }`, MCP over HTTP and SSE, images, embedded context, and `_meta.steering.supported` **[V]**. No `systemPrompt`, `delete`, or `logout`.
- `omp acp` accepts `omp`'s launch flags (`--model`, `--thinking`, `--approval-mode`, `--append-system-prompt`, `-e`, `--config`) after the subcommand **[S]** `cli-commands.ts`, `LAUNCH_FLAG_COMMANDS`; **[V]** the spike's launch line.
- Model and thinking level are ACP config options (`model` with values `<provider>/<id>`; `thinking` with category `thought_level`) **[V]**. The account's default was `openai-codex/gpt-5.6-luna` at `high`, so a client that sets neither runs a different model than the team chose.
- **Approvals arrive on two channels.** Built-in tools (bash) ask with `session/request_permission`; extension-wrapped tools (MCP tools, `task`) ask with a form `elicitation/create`, and when the client does not advertise `elicitation.form` they are denied without any request (`Tool call denied by user`) **[V]** first S5 run; **[S]** `createAcpExtensionUiContext`, `extensions/wrapper.ts`.
- **No subagent sessions.** Subagent progress arrives only as omp-specific `rawOutput.details.progress` on the `task` tool call **[V]** S5; **[S]** no `subagent_update` anywhere in `modes/acp`.
- **ACP-declared MCP servers do not reach subagents.** g-scout ran (its marker word, model `openai-codex/gpt-6-luna:low`) and answered "`gremlet.issue_comment` is unavailable" **[V]** S5 rerun. Under `omp --mode rpc` MCP tools reach every subagent (architecture G-3).
- `PromptResponse.usage` (Draft) is sent; `usage_update.cost` includes background subagents **[V]**; **[S]** `#sessionTreeCost`.
- `session/load` and `session/resume` look stored sessions up in the cwd bucket under the account home and ignore `--session-dir`, so the sessions cannot be kept in Gremlet's meta directory **[S]** `#listStoredSessions` calls `SessionManager.list(cwd)` without the session directory. The spike leaves omp's default location.

## 3. Capabilities (rows of architecture section 3.4)

| Capability flag | ACP v1 (the protocol) | ACP as `omp acp` 19.2.1 implements it |
| - | - | - |
| `text_deltas` | yes, `agent_message_chunk` | yes **[V]** |
| `reasoning` | `agent_thought_chunk` when the agent sends it | not observed at effort `low` **[N]** |
| `steer` | no; only the `_session/steering` extension | extension advertised **[V]**, behaviour **[N]** |
| `interrupt` | yes, `session/cancel` | **[N]** |
| `subagent_events` | child sessions, attributed, if the agent exposes them and the client opts in | none; subagent work is a `task` tool call **[V]** |
| `subagent_model` | no (reported, never set by the client) | no (only through roster files outside ACP) |
| `subagent_tools` | no | no; ACP MCP servers do not reach subagents **[V]** |
| `permission_prompts` | `session/request_permission`, per child session when exposed; agents may also use elicitation | yes, on two channels; none for subagents **[V]** |
| `sandbox` | no; only agent-defined modes and config options | modes `default` and `plan` only **[V]** |
| `cost_reported` | cumulative session cost including children (`usage_update`) | yes, cumulative **[V]** |
| `limit_report` | no | no |
| `relocation` | no | no |

## 4. Gaps

In the style of architecture section 3.10: what a team on a generic ACP harness would miss, and what Gremlet shows and does.

| # | Requirement | What ACP cannot do | Nearest thing, and what Gremlet does |
| - | - | - | - |
| G-ACP-1 | AGT-18, TEAM-3: the roster | The client cannot define subagents, their instructions, model, or tools. Subagents are the agent's own. | A generic ACP team has a lead only: the roster editor is disabled with "This harness chooses its own subagents; Gremlet cannot define them." A per-harness launch recipe (files plus arguments, as the spike does for omp) can lift this for a known agent, and then that harness declares its own capability values. |
| G-ACP-2 | RUN-10: attributing work to subagents | Subagent sessions exist in the protocol, but exposing them is optional; an agent that does not (omp 19.2.1) shows subagent work only as a tool call of the lead. | Attribute when `subagent_update` arrives. Otherwise the transcript shows the delegation as a lead tool call with its result, marked "subagent activity not reported by this harness", and the declared capability says so. |
| G-ACP-3 | AGT-10: account and limit state | No auth-state query (Draft RFD), no plan, no limit windows; a limit shows only as a failed turn. | The account card shows "sign-in and limits are not reported over ACP"; the first run is the sign-in check. A limit is inferred from the turn's error and labelled as inferred; the run waits and retries as for G-5. |
| G-ACP-4 | AGT-9: usage and cost | Cost is cumulative per session (including children), not per request or per subagent; per-turn tokens are a Draft RFD; no per-model breakdown. | A run's cost is the difference between the cumulative cost before and after it, which the worker keeps across restarts; tokens when the agent sends them, otherwise none. Per-subagent cost only when child sessions are exposed. All labelled as the harness's own figures. |
| G-ACP-5 | AGT-8, WRK-12: move a session to another worker | No export or import; `session/load` and `resume` reopen only what the same agent store holds. | The issue moves with its workspace checkpoint and Gremlet's transcript, and the target worker starts a new session seeded from the transcript (the G-8 fallback), shown as "session restarted from the transcript on this worker". Native relocation needs a harness-specific recipe. |
| G-ACP-6 | RUN-5: steering | No steer in v1; `_session/steering` is an extension three adapters share. | Use the extension when advertised; otherwise the message waits for the next prompt and the composer says "will be read after the current turn". Interrupt (`session/cancel`) is standard. |
| G-ACP-7 | AGT-5, AGT-7: toolset and instructions | MCP servers per session are standard; whether subagents get them, and whether a system prompt can be added, is up to the agent. | The Gremlet toolset goes through `mcpServers`; lead instructions through `systemPrompt` when advertised, otherwise as a preamble of the first prompt. Where subagents cannot call Gremlet tools (omp over ACP), the team page says so. |
| G-ACP-8 | GOV-10, section 3.8: permissions | `session/request_permission` is standard, but an agent can ask through elicitation instead, or deny when the client lacks a capability; there is no standard approval mode or sandbox. | The adapter advertises form elicitation and answers both channels through the rule engine. A tool denied before any request surfaces as a failed tool call with the agent's text. Confinement: container isolation, as G-7. |
| G-ACP-9 | AGT-4, section 10.4: account homes | No notion of a configuration root; sign-in is "the agent handles it" or a terminal command. | The launch recipe names the agent's config-root variable; without one, a generic ACP harness has one account per worker (whatever the agent finds), and the account page says so. |

## 5. The three MVP harnesses over ACP

Compared with their own interfaces in architecture section 3.1. Nothing here recommends switching.

| Harness | Speaks ACP | What would be lost | What would be gained |
| - | - | - | - |
| Claude Code 2.1.286 | Not natively. `claude-agent-acp` 0.113.0 (agentclientprotocol organization; the ACP agents page links it as Zed's SDK adapter) wraps the Claude Agent SDK 0.3.331, which runs a bundled Claude CLI; `CLAUDE_CODE_EXECUTABLE` selects another **[S]**. Not run. | A second layer with its own version between Gremlet and the pinned CLI; `--agents` rosters, per-subagent tool lists, and `--strict-mcp-config` become whatever the adapter forwards; `can_use_tool` and hook control reduced to ACP option kinds; no limit events. Session files stay where Claude Code writes them, so relocation still needs Gremlet's own handling. | Nothing Gremlet needs that stream-json lacks. The adapter advertises steering and nested subagent transcripts **[S]**. |
| Codex CLI 0.172.0 | Not natively. `codex-acp` 2.12.1 starts the Codex app-server (npm dependency `@openai/codex ^0.172.0`) and translates **[S]**. Not run. | The same app-server one translation further away: `thread/start.config` (roles, `mcp_servers`) only through `CODEX_CONFIG` and session options; `turn/steer` only through `_session/steering`; account and rate-limit reads only through its auth-status extension. | Standard ACP subagent sessions with separate child histories and permissions **[S]**, which Gremlet's app-server mapping already gets from the rollouts. |
| oh-my-pi 19.2.1 | Natively: `omp acp` **[V]**. | Subagent events (G-ACP-2), MCP tools for subagents, `get_state`, control of the session directory, `session pack`/`unpack` relocation, event filters, and the RPC's single approval channel; rosters and instructions still need omp flags **[V]** **[S]**. | Standard config options for model and thinking, a standard cumulative cost, and a client shape shared with other ACP agents. |

**Answer.** None of the three would be better driven through ACP than through its own interface. Claude Code and Codex CLI do not speak ACP themselves: their ACP servers are adapters on top of the interfaces Gremlet already drives (the Agent SDK's stream-json and the Codex app-server), so ACP adds a layer and a version to pin while hiding the roster, per-session configuration, and account features Gremlet relies on. oh-my-pi speaks ACP natively, and the spike shows its ACP is the narrower of its two surfaces: no subagent attribution, no MCP tools for subagents, approvals split across two channels, no relocation. ACP is the right interface for harnesses Gremlet has no adapter for, at the reduced capability level of section 3.

## 6. Spike results

`spikes/harness/target/debug/spike-acp test s1 s2 s5`, then `test s5` once more after a change. Account home `~/.gremlet-spike/accounts/omp-sub` (shared with the omp adapter), model `openai-codex/gpt-6-luna` at `low`, issue `acp-main`. Verdict files in `spikes/harness/results/a/acp/`.

| Test | Verdict | Notes |
| - | - | - |
| S1 | pass with workaround | Two bash calls through `session/request_permission`, paired results, six deltas, usage with cost **[V]** |
| S2 | pass with workaround | `session/resume` in a new process and after a SIGKILL both remembered the first turn **[V]** |
| S5, first run | fail | MCP and `task` approvals denied without a request: the client did not advertise `elicitation.form` |
| S5, after adding elicitation | fail | The lead's call reached the shim; g-scout ran but had no Gremlet tools (ACP MCP servers do not reach omp subagents) |

The workaround in every test is the omp launch recipe outside ACP: roster files through `-e`, lead instructions through `--append-system-prompt`, `--approval-mode`, and a `--config` overlay. `GREMLET_SPIKE_ACP_PURE=1` leaves them out.

Six prompts in total (S1 one, S2 three, S5 two). End-turn token usage over the five completed turns: input 25,659, output 498, cached input 114,176; the killed turn and the subagent's own request are not in it. The session's cumulative cost in omp's last `usage_update` was USD 0.0053 (omp's catalog estimate on a ChatGPT plan).

## 7. Not verified

- S3 (steer through `_session/steering`, interrupt through `session/cancel`), S4, S6, S7, S8: not run, to stay within six prompts.
- The `session/load` replay path, `authenticate`, and the `subagent_update` mapping: written, not exercised (omp never sends `subagent_update`).
- `claude-agent-acp` and `codex-acp`: read from their READMEs and `package.json` on GitHub, not installed or run.
- ACP v2: read for differences only; the spike speaks v1.
