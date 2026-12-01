# Harness research: oh-my-pi (`omp`)

> One of three evidence reports behind [harness-capabilities.md](harness-capabilities.md), written on 2026-11-30. Paths under `~/scratch/gremlet-research/` name the research scratch directory with the probe scripts and raw event streams; it is not part of the repository. Account identifiers, plan names, and machine-specific names have been removed.

Researched 2026-11-30 on the research Mac (macOS arm64). Scratch, probe scripts and raw captured streams are in
`~/scratch/gremlet-research/oh-my-pi-scratch/` (driver: `rpcdrive.py`; streams: `out/<probe>.frames.jsonl`, sent frames `out/<probe>.sent.jsonl`).

Evidence labels: **[verified]** I ran it here (command given) · **[documented]** URL or repo doc · **[source]** file in repo at tag `v19.2.1` · **[inferred]** · **[not verified]** (reason given).
Repo paths like `docs/rpc.md` or `packages/...` mean github.com/can1357/oh-my-pi at tag `v19.2.1`, commit `b55cd1bb664d8ab46ddc77f2a34eb47555dbf1ac` (2026-11-25), cloned to `oh-my-pi-scratch/repo`.

## 1. Versions and sources

| Item | Value | Evidence |
|---|---|---|
| Installed binary | `~/.bun/bin/omp`, a 237 MB compiled Mach-O arm64 binary; `omp --version` prints `omp/19.2.1` | [verified] `omp --version`, `file` |
| Stale package copy | `~/.bun/install/global/node_modules/@oh-my-pi/pi-coding-agent` is **17.3.7**. It is not what runs, because the binary self-updated (`~/.omp/update/`). I read source from git tag `v19.2.1`, not from this directory. | [verified] `jq .version package.json` |
| Repo | github.com/can1357/oh-my-pi, tag `v19.2.1` = `b55cd1bb664d8ab46ddc77f2a34eb47555dbf1ac` | [verified] `git ls-remote --tags`, `git clone --branch v19.2.1` |
| Main docs read (repo, at tag) | `docs/rpc.md`, `docs/session.md`, `docs/session-operations-export-share-fork-resume.md`, `docs/session-switching-and-recent-listing.md`, `docs/task-agent-discovery.md`, `docs/approval-mode.md`, `docs/mcp-config.md`, `docs/mcp-runtime-lifecycle.md`, `docs/hooks.md`, `docs/extensions.md`, `docs/config-usage.md`, `docs/settings.md`, `docs/environment-variables.md`, `docs/providers.md`, `docs/context-files.md`, `docs/system-prompt-customization.md`, `docs/non-compaction-retry-policy.md`, `docs/cli-reference.md`, `sdk/rust/omp-rpc/README.md` | read 2026-11-30 |
| Help captured | `omp --help` and help for `acp agents auth auth-broker auth-gateway session usage stats login token config models plugin dry-balance anthropic` in `oh-my-pi-scratch/help/*.txt` | [verified] |
| Upstream | `pi` 0.84.1 (`@earendil-works/pi-coding-agent`). Its `--help` lists modes `text, json, rpc` only (no ACP), plus `--session-id <id>` (exact id, created if missing), which omp lacks. omp adds subagents (task tool), MCP, approval modes, the ACP server, session pack/unpack and multi-account rotation. | [verified] `pi --help`; [documented] `docs/rpc.md` ("OMP extensions a Pi-family adapter must dialect around") |
| Provider-terms sources | Cited inline in Q5, all read 2026-11-30 | web fetch |

## 2. Capability matrix

| Capability | Supported? | How | Evidence | Caveats |
|---|---|---|---|---|
| Headless start | yes | `omp --mode rpc [flags]` (long-lived JSONL over stdio). Also `omp -p --mode json "<prompt>"` (one-shot) and `omp acp` (ACP server). | [verified] probe a | RPC waits for commands after the `ready` frame. |
| Structured event stream | yes | stdout frames: `ready`, `response`, session events, `prompt_result`, `session_settled`, `extension_ui_request`, subagent frames | [verified] a–f | Custom JSONL, not JSON-RPC. Protocol v2 (`negotiate_protocol`) chunks frames over 1 MiB. |
| Text deltas | yes | `message_update.assistantMessageEvent.type = text_start / text_delta / text_end` | [verified] a, b | Send `set_event_filter {messageUpdates:"delta"}`, or every update carries the full partial message. |
| Reasoning events | yes | `thinking_start / thinking_delta / thinking_end` in `assistantMessageEvent` | [source] `packages/ai/src/types.ts:1844-1846` | [not verified]: no thinking block appeared at `--thinking low` on trivial prompts. OpenAI encrypted reasoning travels in `providerPayload` and is not readable. |
| Tool call and result events | yes | `toolcall_start/delta/end` (model side); `tool_execution_start` {toolCallId, toolName, args}, `tool_execution_update`, `tool_execution_end` {result, isError}; `message_end` with role `toolResult` | [verified] d, e, f2 | MCP tools run as top-level tools only with `tools.commands:false`. By default they are mounted as bash sub-commands, so the event's `toolName` is `bash` (see Q4). |
| Resume by id | yes | `--session-dir <dir> --resume <id-prefix\|path>`; RPC `switch_session {sessionPath}` or `open_session {sessionDir}` | [verified] b | `--resume` with a relative path resolves against the launch cwd (it failed with a relative path in c2). |
| Long-lived process across turns | yes | One `--mode rpc` process, many `prompt` commands | [verified] f2 (two prompts, one process) | |
| Interrupt | yes | `{"type":"abort"}`, plus `abort_and_prompt`, `abort_and_restore_queue`, `abort_and_deliver_queue` | [verified] f2 | Running bash gets "Command aborted". The assistant message ends with `stopReason:"aborted"` and `errorMessage:"Interrupted by user"`. |
| Steer mid-turn | yes | `{"type":"steer","message":...}` or `prompt` with `streamingBehavior:"steer"` | [verified] f2 | With the default `interruptMode:"immediate"`, a running foreground bash command was moved to background job `bg_1` and the steer was injected at the next step. A steer sent to an **idle** session starts a new run ([verified] f1). |
| Queue after turn | yes | `{"type":"follow_up"}` or `prompt` with `streamingBehavior:"followUp"`; `queue_update` frames show the queue | [documented] `docs/rpc.md`; [verified] the queue frames in f1 | Delivery after the turn was not observed, because the f1 run ended early (see probe log). |
| Stop reason | yes | `message.stopReason` ∈ `stop`, `toolUse`, `aborted`, `error` (seen: stop, toolUse, aborted); `prompt_result.status` ∈ `completed`, `aborted`, `error`, with `error {message, provider, model, httpStatus, retryable, code}` | [verified] a, f2; [documented] `docs/rpc.md` | A failed provider turn still yields `success:true` on the prompt response. Use `prompt_result`. |
| Usage per turn | yes | `message_end.message.usage {input, output, cacheRead, cacheWrite, totalTokens, cost{...,total}, premiumRequests}`; RPC `get_session_stats` | [verified] a | Per assistant message, i.e. per model request. Sum them per prompt. |
| Cost | partial | `usage.cost.total` (USD from omp's model catalog), plus `serviceTier` and `duration`/`ttft` on the message | [verified] a | On a subscription login this is an API-equivalent figure, not a charge ([inferred]). |
| Session file location | yes | `<agentDir>/sessions/<encoded-cwd>/<ISO-ts>_<uuidv7>.jsonl` plus artifacts dir `<same name without .jsonl>/`, or any `--session-dir` | [verified] a, c, e | See Q2 for the layout. |
| Session relocation via env/flag | yes | `--session-dir <dir>`, RPC `open_session`, `PI_CODING_AGENT_DIR` (whole agent dir, default profile only), `--profile`/`OMP_PROFILE`, `PI_CONFIG_DIR` | [verified] `--session-dir`, and `PI_CODING_AGENT_DIR` for unpack (c); [documented] `docs/config-usage.md` | `~/.omp/run/session-owners` (leases), `~/.omp/run/daemon` and `~/.omp/logs` stay shared ([documented] `docs/session.md`, [verified] files written). |
| Resume under another cwd | yes | `omp session pack` → `omp session unpack <tar> --cwd <newdir>` → `--resume` | [verified] c: the relocated session answered from history and reported the new cwd | A raw copy also loads (c2), but its header `cwd` stays stale. |
| Resume on another machine | partial | The same pack/unpack is the documented machine-handoff path. `omp session moved` marks the copy left behind as stale. | [verified] only simulated: different agent dir, same OS, home and account | [not verified] another OS, home or account (see Q2 for what breaks). |
| Subagent definition per project | yes | `<cwd>/.omp/agents/<name>.md` | [verified] e | Project agents beat user agents, which beat extension and plugin roots (first-wins by name). |
| Subagent definition per session (inline) | partial | No inline JSON flag. Per process: `-e <dir>` or `--plugin-dir <dir>` where `<dir>/agents/*.md` | [verified] probe g (agent listed in the task tool description, no turn) | Owner-level `~/.omp/agent/agents/*.md` and installed plugin agents also appear and win on a name clash. |
| Per-subagent model | yes | Frontmatter `model:` (one selector, a CSV or an array; `@role` aliases) and `thinking-level:`; or `task.agentModelOverrides` in a `--config` overlay | [verified] e (`modelOverride:["openai-codex/gpt-6-luna"]`); [documented] `docs/task-agent-discovery.md` | |
| Per-subagent tool limits | yes | Frontmatter `tools:` (CSV/array; `[]` = no built-ins); `spawns:` | [verified] e (`tools: read` → listed "read-only"); [documented] | MCP, extension and custom tools stay additive. Subagents run yolo: a `prompt` policy rejects the call. |
| Subagent events in parent stream | yes | `set_subagent_subscription {level:"events"}` → `subagent_lifecycle`, `subagent_progress`, `subagent_event {id, event}` | [verified] e | Off by default. |
| Subagent transcript stored | yes | `<session-artifacts-dir>/<AgentId>.jsonl` (full session: `session_init` with system prompt and tools, messages, tool calls and results) plus `<AgentId>.md` (final output) | [verified] e | No sidechain entries in the parent file. Read it incrementally with RPC `get_subagent_messages {subagentId\|sessionFile, fromByte}`. |
| Parallel subagents | yes | One `task` call with several `tasks[]` items, or async (detached) tasks with `wait` | [documented] `docs/task-agent-discovery.md`; [verified] async/detached mode in e | Parallel fan-out [not verified] (turn budget). |
| Nested subagents | yes | Frontmatter `spawns:`; `task.maxRecursionDepth` (default 2) | [documented] `docs/task-agent-discovery.md` | [not verified] |
| MCP per session (stdio) | partial | `<cwd>/.omp/mcp.json` (or root `mcp.json`/`.mcp.json`) with `${VAR}` expansion from the omp process env; `--plugin-dir <dir>` with `plugin.json` + `mcp.json`; ACP `session/new` `mcpServers` | [verified] d (project file plus env var); [documented] `docs/mcp-config.md`; [source] `packages/coding-agent/src/modes/acp/acp-agent.ts:1439` | There is no `--mcp-config` flag. The project file lives in the workspace. MCP servers are hosted by a per-OS-user omp daemon unless `mcp.shared:false`. |
| MCP per session (HTTP with headers) | partial | `{"type":"http","url":...,"headers":{"Authorization":"Bearer ${TOKEN}"}}` in the same files | [documented] `docs/mcp-config.md` | [not verified]. Plugin-dir `mcp.json` does not expand `${VAR}`. |
| Built-in tool disable | yes | `--tools read,grep,...` (allow-list); `--no-tools` (only the `--tools` built-ins; also drops MCP, LSP, extensions); `tools.approval.<tool>: deny` | [verified] `omp --help`; [documented] `docs/approval-mode.md` | |
| Permission modes | yes | `--approval-mode always-ask\|always-ask-cached\|write\|yolo` (**default yolo**); `--auto-approve` | [verified] d | Approval tiers are read, write and exec. MCP tools count as `write`. |
| Programmatic permission answers | yes | RPC `extension_ui_request {method:"select", title:"Allow tool: X", options:[...]}` → `extension_ui_response {id, value:"Approve"}`; extension `tool_call` hook returning `{block:true}`; `tools.approval.<tool>` allow/deny/prompt | [verified] d; [documented] `docs/hooks.md` | With `--no-ui` a prompt fails closed. No timeout was attached to the select. |
| System prompt append per session | yes | `--append-system-prompt <text\|file>`; `--system-prompt` / `--system-prompt-template` to replace | [verified] `--help`; [documented] `docs/system-prompt-customization.md` | |
| Instruction files | yes | Nearest non-empty `.omp/AGENTS.md`, standalone `AGENTS.md`, `.claude/CLAUDE.md`, `.gemini/GEMINI.md`, `.github/copilot-instructions.md`, `~/.omp/agent/AGENTS.md`, `RULES.md`, `SYSTEM.md`, `APPEND_SYSTEM.md`; `--no-context-files` | [documented] `docs/context-files.md` | Task subagents drop every `AGENTS.md`. |
| Model selection | yes | `--model provider/id`; RPC `set_model {provider, modelId, thinkingLevel?}`; `open_session` with `provider`/`modelId` | [verified] `--model openai-codex/gpt-6-luna` | A resumed session restores its saved model (see Q2). |
| Reasoning effort | yes | `--thinking off\|minimal\|low\|medium\|high\|xhigh\|max\|auto`; RPC `set_thinking_level`; frontmatter `thinking-level` | [verified] `--thinking low` | |
| Subscription login headless | partial | `omp login <provider>` prints the auth URL and reads pasted prompts from stdin; RPC `login {providerId}` emits `open_url`; a Codex device-code flow exists in source | [documented] `docs/providers.md`, `docs/rpc.md`; [source] `packages/ai/src/registry/oauth/openai-codex.ts` (`loginOpenAICodexDevice`) | [not verified]: the rules forbid signing in. RPC refuses `secret:true` prompts. |
| Credential location | yes | `<agentDir>/agent.db` (SQLite, mode 0600), table `auth_credentials(id, provider, credential_type, data, disabled_cause, identity_key, created_at, updated_at)`; same on Linux (XDG dirs can relocate it); no keychain; optional auth broker | [verified] read-only `.schema`; [documented] `docs/providers.md` | Plain SQLite: the `data` column holds the credential (not read). |
| Multiple accounts via config root | yes | One agent dir per member: `PI_CODING_AGENT_DIR=<dir>` or `--profile <name>` / `OMP_PROFILE` (→ `~/.omp/profiles/<name>/agent/`) | [documented] `docs/config-usage.md` | [not verified] with a second login. Inside one agent dir omp **rotates** accounts per provider by itself. |
| API key fallback | yes | `ANTHROPIC_API_KEY`, `OPENAI_API_KEY`, `GEMINI_API_KEY`, … ; `--api-key` | [verified] `--help` | Stored OAuth outranks env API keys ([documented] `docs/providers.md`). |
| Signed-in identity query | yes | `omp usage accounts` (identity keys `email:<…>\|org:<…>` and plan); `omp usage --json` (`reports[].metadata.{email,planType,credentialId}`); RPC `get_logout_accounts` | [verified] (output redacted) | Needs network. Offline: the `identity_key` column of `auth_credentials`. Never use `omp token` (prints tokens). |
| Rate-limit / limit-window reporting | yes | `omp usage --json` (`reports[].limits[].{status, window.{id,durationMs,resetsAt}, amount.usedFraction}`); RPC `get_state.usageLimit {stage, resetsAtSec}` (Claude only); `auto_retry_start/end`; `prompt_result.error` | [verified] `omp usage --json --redact`; [documented] `docs/rpc.md`, `docs/non-compaction-retry-policy.md` | No RPC command returns `omp usage` data, and no event carries `usageLimit`. |
| Terms allow automated use of subscription | **no / partial** | Anthropic: prohibited, and omp presents itself as Claude Code. Google (Gemini CLI / Antigravity OAuth): prohibited. OpenAI: has an open-source program, but omp uses Codex CLI's OAuth client instead of it. Copilot: officially endorsed only for OpenCode. | [documented] + [source], see Q5 | Conflicts with the PRD mitigation "only the provider's official CLI and official login are used". |

## 3. Findings per question

### Q1. Programmatic control

**Ways to drive omp without the TUI**
- `omp --mode rpc`: long-lived JSONL over stdio. Custom protocol, v1 by default, v2 on request (lossless chunking). It is the richest surface and the one recommended below. [verified]
- `omp --mode rpc-ui`: same as RPC, but tool UI (the `ask` tool's HTML `form`) is sent to the host. [documented] `docs/rpc.md`
- `omp -p [--mode json] "<prompt>"`: one-shot. JSON mode prints a session header and then events as JSONL; it omits partial snapshots and opaque provider replay payloads. A nonzero exit code means a terminal failure; `--max-cost` exits 3. [documented] `docs/cli-reference.md`
- `omp acp`: Agent Client Protocol server (`session/new` with `mcpServers`, `session/load`, `session/resume`, `session/request_permission`). [verified] `omp acp --help`; [source] `packages/coding-agent/src/modes/acp/acp-agent.ts`
- TypeScript SDK: `createAgentSession()` from `@oh-my-pi/pi-coding-agent`. [documented] `docs/sdk.md`
- Generated RPC clients: TypeScript, Python (`omp-rpc`), Go, and Rust (`sdk/rust/omp-rpc`, crate `omp-rpc` 0.1.0, MIT, `publish = false`). The Rust client already does v2 negotiation, chunk reassembly, `prompt_and_wait`, host tools and process-group teardown. [source] `sdk/rust/omp-rpc/README.md`

**Start a session headless** [verified] probe a:
```
cd <workspace>
omp --mode rpc --model openai-codex/gpt-6-luna --thinking low --session-dir <dir>
→ {"type":"ready","protocolVersion":1,"supportedProtocolVersions":[1,2],"maxFrameBytes":1048576,"maxReassembledFrameBytes":67108864,"supportsBashExcludeFromContext":true}
← {"id":"neg","type":"negotiate_protocol","protocolVersion":2}
→ {"id":"neg","type":"response","command":"negotiate_protocol","success":true,"data":{"protocolVersion":2}}
← {"id":"flt","type":"set_event_filter","events":null,"messageUpdates":"delta"}
← {"id":"sub","type":"set_subagent_subscription","level":"events"}
← {"id":"p1","type":"prompt","message":"Reply with the single word OK"}
→ {"id":"p1","type":"response","command":"prompt","success":true}          (ack = admitted, not done)
```
The session file is created lazily, after the first assistant message. `get_state` returns `sessionId` and `sessionFile`. [verified] a; [documented] `docs/session.md`

**Event schema** (captured, redacted, shortened with `…`):
```
{"type":"agent_start"}
{"type":"turn_start"}
{"type":"message_start","messageId":"msg-1","message":{"role":"user","content":[{"type":"text","text":"…"}],"attribution":"user","timestamp":…}}
{"type":"message_end","messageId":"msg-1","message":{…same…}}
{"type":"message_start","messageId":"msg-2","message":{"role":"assistant","content":[…],"api":"openai-codex-responses","provider":"openai-codex","model":"gpt-6-luna","usage":{…zeros…},"stopReason":"stop","credentialId":<n>}}
{"type":"message_update","messageId":"msg-2","message":{"role":"assistant"},"assistantMessageEvent":{"type":"text_start","contentIndex":0,"block":{"type":"text","text":"","textSignature":"{…}"}}}
{"type":"message_update",…,"assistantMessageEvent":{"type":"text_delta","contentIndex":0,"delta":"OK"}}
{"type":"message_update",…,"assistantMessageEvent":{"type":"text_end","contentIndex":0,"content":"OK","block":{…}}}
{"type":"message_end","messageId":"msg-2","message":{"role":"assistant","content":[{"type":"text","text":"OK","textSignature":"…"}],
   "usage":{"input":9538,"output":5,"cacheRead":0,"cacheWrite":0,"totalTokens":9543,"cost":{"input":0.00095,"output":0.0000025,"cacheRead":0,"cacheWrite":0,"total":0.00096},"premiumRequests":0},
   "stopReason":"stop","responseId":"resp_…","serviceTier":"default","providerPayload":{"type":"openaiResponsesHistory",…},"duration":1137.7,"ttft":984.8,"completedAt":…}}
{"type":"turn_end","message":{…},"toolResults":[]}
{"type":"agent_end","messages":[…],"isTerminal":true,"yielded":true}
{"type":"prompt_result","id":"p1","agentInvoked":true,"status":"completed","sessionSettled":true}
{"type":"session_settled"}
```
Tool frames [verified] d and f2:
```
{"type":"message_end","message":{"role":"assistant","content":[{"type":"toolCall","id":"call_…|fc_…","name":"bash","arguments":{"command":"sleep 15",…}}],"stopReason":"toolUse",…}}
{"type":"tool_execution_start","toolCallId":"call_…|fc_…","toolName":"bash","args":{"command":"sleep 15","pty":false,"async":false}}
{"type":"tool_execution_update",…}   (streamed partial output)
{"type":"tool_execution_end","toolCallId":"…","toolName":"mcp__gremlet_ping","isError":false,
   "result":{"content":[{"type":"text","text":"GREMLET-PONG-42 token=set"}],"details":{"serverName":"gremlet","mcpToolName":"ping","rawContent":[…],"provider":"native","providerName":"OMP"}}}
{"type":"message_end","message":{"role":"toolResult","toolCallId":"…","toolName":"…","content":[…]}}
```
- Reasoning: `assistantMessageEvent.type` is `thinking_start`, `thinking_delta` or `thinking_end` (`thinking_end` carries `block` with `thinkingSignature`). [source] `packages/ai/src/types.ts:1844`; [documented] `docs/rpc.md`. Not observed here.
- Subagent frames: shown in Q3.
- Errors: a failed provider turn ends with `agent_end` whose last assistant message has `stopReason:"error"` and `errorMessage`, then `prompt_result {status:"error", error:{message, provider?, model?, httpStatus?, retryable, code?}}`. `code:"cost_cap"` means the `--max-cost` cap was hit. [documented] `docs/rpc.md`
- Retries: `auto_retry_start {attempt, maxAttempts, delayMs, errorMessage}` and `auto_retry_end {success, attempt, finalError?, retryErrors?}`. [documented] `docs/non-compaction-retry-policy.md`
- Other frames seen: `queue_update {steering[], followUp[], liveSteered}`, `available_commands_update`, `advisor_cost_changed`, `extension_ui_request {method:"setWidget"}` (from the bundled autoresearch extension), and `notice` (persistence warnings).
- Settling: `agent_end.yielded` / `isTerminal` mark the turn's end; `prompt_result` completes the prompt; `session_settled` means no background job can wake the session again.

**Resume by id**: `omp --mode rpc --session-dir <dir> --resume 01a22df8` (id prefix) or `--resume <abs path>`. The session id is unchanged and the file is appended. The resumed turn read 9,344 cached tokens. [verified] b. At runtime, `{"type":"open_session","sessionDir":"<dir>"}` continues the newest session in that dir, or creates one if none exists. [documented] `docs/rpc.md`

**Interrupt** [verified] f2:
```
← {"id":"ab","type":"abort"}
→ tool_execution_end {toolName:"bash", isError:true, result:"Command aborted"}
→ message_end {role:"assistant", content:[], stopReason:"aborted", errorMessage:"Interrupted by user"}
→ agent_end {isTerminal:true, yielded:true}
→ {"id":"ab","type":"response","command":"abort","success":true}
→ {"type":"prompt_result","id":"p2","agentInvoked":true,"status":"aborted","sessionSettled":true}
```
The session settled within 10 ms of the abort landing.

**Steer vs queue** [verified] f2:
```
← {"id":"s1","type":"steer","message":"Additionally, end your final reply with the word STEERED."}  (3 s into `sleep 15`)
→ queue_update {steering:[…], liveSteered:0}; response steer success
→ tool_execution_end bash: "Backgrounded early to handle an incoming message; the command keeps running. Backgrounded as job bg_1 …"
→ queue_update {liveSteered:1}; turn_start; message_end {role:"user", content:"Additionally, …STEERED."}
→ model calls `wait` on bg_1 → final assistant text "DONE STEERED"
```
- The steer is delivered at the next step boundary. With `interruptMode:"immediate"` (the default), long foreground tools are cooperatively moved to background jobs. `set_interrupt_mode {mode:"wait"}` lets them finish first. [documented] `docs/rpc.md`
- `follow_up` (or `prompt` with `streamingBehavior:"followUp"`) queues a message for after the agent would otherwise stop. `remove_queued_message` and `promote_queued_message` edit the queue. `prompt` without `streamingBehavior` while streaming **fails**. [documented] `docs/rpc.md`
- A `steer` sent to an idle session starts a new run (`agent_start`). [verified] f1

**Process model**: one long-lived process across turns. [verified] f2. Closing stdin drains, disposes, writes a `session_exit {kind:"normal"}` entry and exits 0. [verified] c2 shows the `session_exit` entry; [documented] `docs/rpc.md`. A run still active when stdin closes is aborted. [verified] f1

**Process killed mid-turn** [documented] `docs/session.md` and `docs/session-operations-export-share-fork-resume.md`; [not verified] (no turn budget left):
- Each completed entry is appended synchronously, without fsync. Streaming partial text is **not** persisted.
- A `custom:tool_execution_start` marker is written before each tool runs. [verified] it is present in the files.
- SIGKILL writes no `session_exit`. On the next open, exit diagnostics close unfinished tool calls with "outcome unknown" results and an interrupted-turn abort.
- `--restore` (interactive only) also re-runs that turn and revives subagents left mid-turn. Over RPC, the `resume` command continues: "A prompt the model has not answered yet runs again as is."
- A crashed process leaves its rewrite temps, which `omp gc` removes.

### Q2. Session storage

**Layout** (default agent dir `~/.omp/agent`) [verified] by file listings and `docs/session.md`:
```
<agentDir>/sessions/<bucket>/<ISO-ts>_<uuidv7>.jsonl     main transcript
<agentDir>/sessions/<bucket>/.<same>.jsonl.lock.os        transient lock sidecar
<agentDir>/sessions/<bucket>/<ISO-ts>_<uuidv7>/           artifacts dir: <AgentId>.jsonl + <AgentId>.md per subagent,
                                                           nested <AgentId>/<Child>.jsonl, spills for local://N.log
<agentDir>/blobs/<sha256>                                  content-addressed images ("blob:sha256:<hash>" refs)
<agentDir>/agent.db                                        credentials, usage caches/history, model_usage, settings
<agentDir>/history.db                                      prompt history, session_titles, session_recaps (not needed for replay)
<agentDir>/custom-session-files/<hash>                     marker naming a session file outside the managed root
                                                           (written for every --session-dir session)
<agentDir>/terminal-sessions/<terminal-id>                 TUI breadcrumbs (cwd + session path)
~/.omp/run/session-owners/<session-id>.lock                ownership lease; shared across profiles
~/.omp/run/daemon/…  (modules/mcp/cache.db)                per-OS-user daemon: MCP host and tool-list cache
~/.omp/logs/omp.<date>.<pid>.log                           per-process debug log
```
- `<bucket>` encodes the canonical cwd: `-<home-relative path with / → ->` under home (seen: `-scratch-gremlet-research-oh-my-pi-scratch-projB`), `-tmp-<rel>` under the temp root, `--<absolute-encoded>--` elsewhere (seen for paths on other volumes).
- `--session-dir` replaces the bucket entirely. [verified]

**Format**: JSONL [verified] a, c, e.
- Line 1 is a fixed 256-byte title slot `{"type":"title","v":1,"title":"","updatedAt":…,"pad":"…"}`.
- Then the header `{"type":"session","version":3,"id":"<uuidv7>","timestamp":…,"cwd":"<abs>", "parentSession"?, "previousSessionFiles"?}`.
- Then tree entries `{type, id (8 hex), parentId, timestamp, runtime, …}`. Types seen: `model_change`, `thinking_level_change`, `custom` (`date-cwd-reminder`, `system-prompt-digest`, `tool_execution_start`, `session_exit`, `tool_approval_requested/resolved`), `message`, `credential_pin`, `custom_message` (`session-transfer`), and `session_init` (subagents).
- Assistant `message` keys: `api, provider, model, content[], usage, stopReason, responseId, serviceTier, providerPayload, credentialId, contextSnapshot, duration, ttft, completedAt`.
- Content blocks: `text` (+`textSignature`), `thinking` (+`thinkingSignature`), `toolCall {id, name, arguments}`. Tool results are `role:"toolResult"` with `toolCallId`/`toolName`.
- Strings over 500 k characters are truncated on persist, except signed or encrypted provider blocks. [documented] `docs/session.md`

**Keying**: the session id (UUIDv7) appears in the filename and the header. Lookup:
- `--resume` searches the session dir, then all managed buckets.
- An explicit `--session-dir` disables the global fallback. [documented] `docs/session.md`
- RPC `open_session` keys by directory. [documented]

**Export, import and fork**:
- `omp session pack <file|id> <out.tar>` writes a tar of `manifest.json {version:1,id,cwd,omp}`, `session.jsonl`, `artifacts/…` (subagent transcripts included) and `blobs/<sha256>`. [verified] c, [source] `packages/coding-agent/src/session/session-transfer.ts`
- `omp session unpack <tar> --cwd <dir>` validates everything and puts blobs in the local store. It then writes the journal into `<agentDir>/sessions/<bucket(dir)>/`, **rewrites the header `cwd`**, appends a model-visible `custom_message {customType:"session-transfer", details:{kind:"arrived", fromCwd, cwd}}`, and prints the new path.
  - If a local copy is a prefix of the archive, it is replaced.
  - If a local copy diverged, the archive lands as a fork with a new id.
- `omp session moved <file> --to <label>` appends a `departed` marker. Resuming that stale copy forks it.
- Also available: RPC `fork`, `branch`, `export_html`; `--export` (HTML); `omp anonymize`; `--from-claude` and `--from-codex` imports. [verified] `--help`

**Cross-path restore** [verified] c and c2:
1. `omp session pack sessA/<f>.jsonl out/sessA.tar`
2. `PI_CODING_AGENT_DIR=<scratch>/agentB omp session unpack out/sessA.tar --cwd <scratch>/projB`. A fresh agent dir stands in for "another machine"; unpack needs no credentials.
3. From `projB`: `omp --mode rpc --session-dir <agentB bucket> --resume 01a22df8`, then the prompt.

The model answered `OK $HOME/…/oh-my-pi-scratch/projB`. It recalled the first-turn word and used the new cwd; same session id, `messageCount` 5 → 7. In c2, a raw `cp` of the jsonl (header cwd edited to a nonexistent `/Users/nobody/projX`), resumed by absolute path from `projC`, loaded all 4 messages without a prompt (RPC never asks). Its header `cwd` stays stale.

**What breaks or needs care when moving**:
- cwd-keyed lookup: avoided by always passing `--session-dir` (or `open_session`). [verified]
- Header `cwd`: rewritten only by `unpack`. If the recorded cwd is not enterable, the launch directory is used. [documented] `docs/session.md`, `docs/session-switching-and-recent-listing.md`
- Absolute paths inside old tool calls and results are **not** rewritten. omp only adds the "arrived" notice telling the model that old paths under `fromCwd` now live under `cwd`. [verified] c
- `previousSessionFiles` records the unpack staging temp path (`/var/folders/…/omp-session-unpack-…`). Harmless, but it leaks paths. [verified] c
- Subagent transcript headers carry `parentSession: "<absolute path of parent .jsonl>"` [verified] e. Unpack does not appear to rewrite them [inferred from `session-transfer.ts`, which only relocates the main journal]. Cold revival of an old subagent on the new machine is [not verified].
- `credentialId` on every assistant message is the local `agent.db` row id, and `credential_pin` holds a pseudonymous account hash used to re-pin OAuth traffic. On another machine or account the ids differ: replay is not blocked, but the pin will not match. [verified] fields present; behaviour [inferred]
- Model and provider binding: resume restores the saved model and **fails** with `Could not restore model <provider/id>` if that provider has no credentials there. Override with `open_session`/`switch_session` `provider`+`modelId` or `--model`. [documented] `docs/rpc.md`
- Encrypted or signed reasoning (`providerPayload`, `thinkingSignature`, OpenAI encrypted reasoning items, Anthropic signed thinking) is kept byte-exact and is bound to the provider and probably the org. Resuming under a different account or provider may need omp's strip and repair logic (`omp gc --strip` exists for idle sessions). [documented] `docs/session.md`; cross-account behaviour [not verified]
- Ownership lease: keyed by session id in `~/.omp/run/session-owners`. If another live process on the same OS user writes the same id, the new writer moves to a sibling file with a **new id**. Gremlet must never run two processes on one session. [documented] `docs/session.md`
- SQLite side stores (`history.db` titles and recaps, `agent.db` usage) are not needed to resume. The artifacts dir and blobs are needed; `pack` includes both. [source]
- Another OS or home: the bucket name depends on home-relative versus absolute paths, which `--session-dir` makes irrelevant. Windows path handling is [not verified].

**Relocating the config root per process**:
- `PI_CODING_AGENT_DIR=<dir>`: whole agent dir; default profile only.
- `--profile <name>` / `OMP_PROFILE`: `~/.omp/profiles/<name>/agent`.
- `PI_CONFIG_DIR`: the dirname under home.
- XDG variables on macOS and Linux apply only if the target dirs already exist.

[documented] `docs/config-usage.md`, `docs/environment-variables.md`. [verified] `PI_CODING_AGENT_DIR` for unpack (c), which created only `sessions/` and `custom-session-files/` there. The run dir (`~/.omp/run`), logs and natives stay shared.

### Q3. Subagents

**Definition format** [documented] `docs/task-agent-discovery.md`; [verified] e: Markdown with YAML frontmatter; the body is the system prompt.
- Required: `name`, `description`.
- Optional: `tools` (CSV/array), `spawns` (`*`, CSV or array), `model` (selector, CSV or array, with `@role` aliases), `thinking-level` / `thinking`, `output` (schema), `blocking`, `structured`, `autoloadSkills`, `read-summarize`, `prewalk`, `advisor`.
- Reserved names: `main`, `sub`.

**Discovery precedence** (first-wins by exact name):
1. nearest project `.omp/agents/*.md`
2. `~/.omp/agent/agents/*.md`
3. `<root>/agents/` for `-e/--extension` dirs, configured extensions and installed plugins
4. Claude marketplace plugins (gated)
5. bundled: `task`, `sonic`, `scout`, `reviewer`, `security-reviewer`

`.claude/agents` is ignored.

**Per project / per session**:
- Per project: `<workspace>/.omp/agents/<name>.md` [verified] e.
- Per process: `omp -e <dir>` or `omp --plugin-dir <dir>` with `<dir>/agents/<name>.md` (the plugin dir also needs `plugin.json`) [verified] probe g. The agent appeared in the `task` tool description; no turn spent.
- There is no inline-JSON agent flag.
- The owner's own user-level agents and installed plugin agents appeared in every session here [verified] g, so roster isolation requires a dedicated agent dir or profile.

**Invocation** [verified] e: the lead calls the `task` tool with `{"context":"…","tasks":[{"agent":"echoer","task":"…","solutionSpace":"…","name?":"…"}]}`.
- `context` is required. The first call without it failed: "Missing `context`".
- In RPC mode the task ran **async/detached**: the result said "Spawned agent `RequiredLouse` (job …)", and the lead then called `wait`. Agent definitions can force `blocking: true`. RPC pins async/background defaults ([documented] `docs/rpc.md` startup notes).
- Parallel: several `tasks[]` items in one call. Nesting: `spawns`, depth capped by `task.maxRecursionDepth` (default 2). Both [documented], [not verified].

**In the parent stream** [verified] e, after `set_subagent_subscription {level:"events"}`:
```
{"type":"subagent_lifecycle","payload":{"id":"RequiredLouse","agent":"echoer","agentSource":"project","parentToolCallId":"call_…|fc_…","detached":true,"status":"started","sessionFile":"<sessDir>/<ts>_<id>/RequiredLouse.jsonl","index":0}}
{"type":"subagent_progress","payload":{"index":0,"agent":"echoer","task":"…","assignment":"…","progress":{"id":"RequiredLouse","status":"running|completed","recentTools":[],"recentOutput":["ECHOER-OK"],"toolCount":0,"requests":1,"tokens":5065,"cost":0.00051,"durationMs":1242,"modelOverride":["openai-codex/gpt-6-luna"],"contextWindow":872000,…}}}
{"type":"subagent_event","payload":{"id":"RequiredLouse","event":{"type":"message_update",…}}}   (the subagent's full session events)
{"type":"subagent_lifecycle","payload":{…,"status":"completed"}}
```
The parent sees the work as `task` → `wait` tool calls whose results contain `<task-result id=… agent=… status=…>`. `get_subagents` returned `[]` after completion: the registry lists live agents only.

Subagent control over RPC [documented] `docs/rpc.md`:
- `get_subagent_messages {subagentId|sessionFile, fromByte}` reads a transcript incrementally (registered files only).
- `steer_subagent {subagentId, message}`
- `cancel_subagent {subagentId}`

**Transcripts** [verified] e: `<parent-artifacts-dir>/<AgentId>.jsonl` is a complete session.
- Header: `parentSession` = parent file path.
- `session_init {agent, systemPrompt[], task, tools[], mountedTools, spawns, readOnly, resolvedModel}`.
- `model_change`, `thinking_level_change`, the user task, assistant messages (with reasoning blocks when the model emits them), `toolResult` messages, `credential_pin`, `session_exit`.
- `<AgentId>.md` holds the final output.
- The parent `.jsonl` has no sidechain entries.
- Subagents run headless with `approvalMode: yolo`. A tool resolving to `prompt` is rejected. [documented] `docs/approval-mode.md`

### Q4. Tool injection

**MCP for one session** [verified] d. File `<workspace>/.omp/mcp.json`:
```json
{"mcpServers":{"gremlet":{"type":"stdio","command":"/opt/homebrew/bin/python3","args":["<scratch>/mcp_server.py"],"env":{"GREMLET_TEST_TOKEN":"${GREMLET_TEST_TOKEN}"}}}}
```
Launched as `GREMLET_TEST_TOKEN=dummy omp --mode rpc … --config overlay-d.yml --approval-mode always-ask`, with `overlay-d.yml` = `mcp: {shared: false}` and `tools: {commands: false}`.
- Results: the tool registered as `mcp__gremlet_ping`; the server saw the expanded env (`token=set`) and the workspace as its cwd.
- omp opened the server twice: one process for `initialize` + `server/discover`, a second for `initialize` + `tools/list` + `tools/call`.
- In the stream: a `tool_execution_start` / `tool_execution_end` pair with `details.serverName` and `details.mcpToolName`.

Other routes:
- **HTTP**: `{"type":"http","url":"…","headers":{"Authorization":"Bearer ${TOKEN}"}}`; `${VAR}` / `${VAR:-default}` are expanded in `command, args, env, cwd, url, headers` for OMP-native and root `mcp.json` files only. [documented] `docs/mcp-config.md`; [not verified]
- **Without touching the workspace**:
  - (a) `--plugin-dir <private dir>` containing `plugin.json` + `mcp.json`. Plugin env and headers are *not* `${}`-expanded, so the token would sit on disk. [documented]
  - (b) ACP `session/new` `mcpServers`. [source]
  - (c) RPC **host tools**: `set_host_tools` registers tool schemas, and the worker answers `host_tool_call` with `host_tool_result` over the same stdio. No MCP involved. [documented] `docs/rpc.md`
  - There is no `--mcp-config` flag, and I found no `--config` key for servers. [not verified]
- **Shared hosting**: by default every MCP server runs under the per-OS-user omp daemon and is shared between sessions with equal command, args, cwd, env and credential-like inherited env. Set `mcp.shared: false` for in-session hosting. The daemon's tool-list cache is `~/.omp/run/daemon/modules/mcp/cache.db`. [documented] `docs/mcp-config.md`; [verified] the daemon started and cache.db changed
- **Foreign configs**: omp also imports MCP servers from project `.claude/.mcp.json`, `.cursor/mcp.json`, `.vscode/mcp.json`, `.codex/config.toml`, `opencode.json` and `.gemini/settings.json`. User-level foreign roots are off unless `enabledProviders` lists them. [documented]
- **Default mounting**: with the default `tools.commands: true`, discoverable tools (MCP included) are mounted as **bash sub-commands**. The model runs `mcp__x --flag v` inside a `bash` call, the event `toolName` is `bash`, and dispatch details appear under `details.toolCommands`. Gremlet should set `tools.commands: false`. [documented] `docs/rpc.md`

**Permissions per session and per subagent** [documented] `docs/approval-mode.md`:
- Session mode: `--approval-mode` or `tools.approvalMode`.
- Per-tool policy: `tools.approval: {bash: prompt, read: allow, mcp__server_tool: deny}`, keyed by the final registered name, in a `--config <file>` overlay. Runtime flags beat overlays, which beat project and then global config.
- Folders that always prompt: `tools.restrictedFolders`.
- Bash rules: `bash.patterns` allow/prompt/deny.
- Per subagent: `tools:` frontmatter plus the user `deny` policies (still absolute). Subagents cannot prompt.

**Disable built-ins**: `--tools read,grep,glob,edit,write,bash` (allow-list), `--no-tools`, `--no-lsp`, `--no-extensions` (explicit `-e` still loads), `--no-skills`, `--no-rules`, `--no-context-files`. [verified] `--help`

### Q5. Accounts

**Login flow** [documented] `docs/providers.md`, `docs/rpc.md`; [not verified]: the rules forbid it.
- `omp login <provider>` (e.g. `anthropic`, `openai-codex`, `github-copilot`, `google-gemini-cli`, `google-antigravity`, `xai-oauth`, …) prints the authorization URL, tries to open a browser, and reads pasted codes or redirect URLs from stdin, so it works over SSH or a remote terminal.
- The Codex provider also has a device-code flow (`loginOpenAICodexDevice`, [source] `packages/ai/src/registry/oauth/openai-codex.ts`).
- RPC `login {providerId}` emits `extension_ui_request {method:"open_url", url, launchUrl?}` and non-secret `input` prompts. `secret:true` prompts are refused.
- `omp auth export | ssh host omp auth import -` copies credentials between machines. It exists, but Gremlet must not use it (credentials leave the official flow).

**Where credentials live** [verified] schema only, values not read; [documented]:
- macOS and Linux: `<agentDir>/agent.db`, i.e. `~/.omp/agent/agent.db`, mode `0600`, SQLite with WAL.
- Table `auth_credentials(id, provider, credential_type, data, disabled_cause, identity_key, created_at, updated_at)`, plus `auth_credential_blocks` (rate-limit blocks), `auth_credential_refresh_leases`, `usage_history`, `client_usage`.
- No keychain. On Linux, XDG `XDG_DATA_HOME/omp` can relocate it if it already exists.
- Optional shared broker: `omp auth-broker` (an encrypted snapshot cache in `~/.omp/cache/auth-broker-snapshot.enc`).

**Second account on one machine**: give each member an isolated agent dir with its own `agent.db`, via `PI_CODING_AGENT_DIR=<member dir>` or `--profile <member>`. [documented] `docs/config-usage.md`: "A profile sees only its own OMP config". [not verified]: needs a second login.

Within one agent dir, omp **automatically ranks and rotates** several OAuth accounts per provider and is usage-limit aware: `dry-balance`, `task.agentAccountPools`, `omp usage reset`. [documented] `docs/providers.md`. A per-member agent dir is therefore mandatory, or omp may serve member A's run from member B's account. [inferred]

**API key fallback**: provider environment variables (`ANTHROPIC_API_KEY`, `OPENAI_API_KEY`, `GEMINI_API_KEY`, `COPILOT_GITHUB_TOKEN`, …) or `--api-key`. Precedence, highest first [documented] `docs/providers.md`:
1. runtime/CLI key
2. stored OAuth
3. login-sourced API key
4. extension
5. environment variable
6. other stored key

**Identity and plan without the token** [verified], output redacted:
- `omp usage accounts` prints `<provider>\n  email:<email>|org:<id>  <plan>` per account.
- `omp usage --json [--redact]` gives `reports[].metadata.{email, accountId, orgId, orgName, planType, credentialId, allowed}`.
- Which providers the agent directory holds a login for, in oh-my-pi's own names (`anthropic`, `openai-codex`, `xai-oauth`, `google-gemini-cli`, ...): `omp usage --json` 19.2.1 has the top-level keys `reports`, `accountsWithoutUsage`, `disabledCredentials`, `capacity`, and `generatedAt`. The logins are the providers of `reports[]` and of `accountsWithoutUsage[]` entries whose `type` is not `api_key`; `disabledCredentials[]` lists tombstones of disabled OAuth logins and is not a login. This is what the adapter reports (TMW-97); it reads no table of `agent.db`. [verified] on a machine with xai-oauth, openai-codex, and anthropic logins and a litellm key; output redacted, structure only.
- The `identity_key` column (`email:…|org:…` or `account:…`) is readable offline with `sqlite3 'file:…agent.db?mode=ro' "select provider, identity_key from auth_credentials"`.
- RPC `get_logout_accounts {providerId}` gives `{credentialId, provider, label, detail, type, active}`. [documented]
- Never call `omp token` (it prints raw tokens).

**Usage and limit state** [verified] `omp usage --json --redact` (one network fetch, no model turn):
```
{"provider":"openai-codex","metadata":{"planType":"<plan>","credentialId":<n>,"allowed":true,…},
 "limits":[{"id":"openai-codex:primary","label":"7 days","status":"ok",
            "window":{"id":"7d","label":"7 days","durationMs":604800000,"resetsAt":<epoch ms>},
            "amount":{"usedFraction":0,"unit":"percent"}}],
 "resetCredits":{…}}
capacity.openai-codex[0] = {"window":"7d","durationMs":604800000,"meter":"chat","accounts":1,"usedAccounts":0,"remainingAccounts":1}
```
- Also available: `omp usage --history --days N` (hourly snapshots) and `omp usage clients`.
- In-session signals: RPC `get_state.usageLimit {stage:"wrap_up"|"low_priority", resetsAtSec, allowanceLeftPercent?}` (Claude only, no event); `auto_retry_start {delayMs, errorMessage}`; `prompt_result.error {httpStatus, retryable}`. [documented] `docs/rpc.md`
- omp honours `retry-after*` and `x-ratelimit-reset*` headers and can wait for usage resets (`retry.waitForUsageReset`). [documented] `docs/non-compaction-retry-policy.md`

**Provider terms on third-party, automated use of a consumer subscription** (all read 2026-11-30):

- **Anthropic. Prohibited, and omp impersonates Claude Code.**
  - Consumer Terms, https://www.anthropic.com/legal/consumer-terms: users may not, "Except when you are accessing our Services via an Anthropic API Key or where we otherwise explicitly permit it, … access the Services through automated or non-human means, whether through a bot, script, or otherwise."
  - https://code.claude.com/docs/en/legal-and-compliance: "OAuth authentication is intended exclusively for purchasers of Claude Free, Pro, Max, Ultra, Team, and Enterprise subscription plans and is designed to support ordinary use of Claude Code and other native Anthropic applications." Also: "Anthropic does not permit third-party developers to offer Claude.ai login into their own applications, or to route requests through Free, Pro, Max, or Ultra plan credentials on behalf of their users. Moreover, developers may not collect, store, or intermediate Claude.ai credentials or session tokens — sign-in to a Claude account must complete through Anthropic's own flow."
  - https://support.claude.com/en/articles/13189465-log-in-to-your-claude-account: "Use of third-party tools that misrepresent their identity to Anthropic's servers, attempt to route third-party traffic against subscription limits, or otherwise violate applicable terms or policies is prohibited and such use may be enforced against."
  - Enforcement history: since 4 April 2026, Claude subscriptions "no longer cover usage on third-party tools like OpenClaw" (https://www.theverge.com/ai-artificial-intelligence/907074/anthropic-openclaw-claude-subscription-ban; https://techcrunch.com/2026/04/04/anthropic-says-claude-code-subscribers-will-need-to-pay-extra-for-openclaw-support/). Accounts were banned for spoofing the Claude Code harness in January (https://venturebeat.com/technology/anthropic-cracks-down-on-unauthorized-claude-usage-by-third-party-harnesses).
  - omp's own code: OAuth requests send `User-Agent: claude-cli/<ver> (external, cli)`, `x-app: cli` and `X-Claude-Code-Session-Id` [source] `packages/ai/src/providers/anthropic-headers.ts:226-243`, `packages/ai/src/providers/claude-code-fingerprint.ts:38`. Login bootstrap sends `User-Agent: claude-code/<ver>` [source] `packages/ai/src/registry/oauth/anthropic.ts:59`.
  - The upstream issue asking to make this policy-safe was closed "Not planned": https://github.com/can1357/oh-my-pi/issues/12487.
- **Google (Gemini CLI / Antigravity OAuth). Prohibited.**
  - https://geminicli.com/docs/resources/tos-privacy/: "Directly accessing the services powering Gemini CLI (for example, the Gemini Code Assist service) using third-party software, tools, or services (for example, using OpenClaw with Gemini CLI OAuth) is a violation of applicable terms and policies. Such actions may be grounds for suspension or termination of your account."
  - https://antigravity.google/terms/: "Using third party software, tools, or services to access the Service (e.g. using OpenClaw with Antigravity OAuth) is a breach of this Agreement."
  - omp still offers both logins (`google-gemini-cli`, `google-antigravity`).
- **OpenAI (ChatGPT/Codex). Program exists, but omp does not use it.**
  - https://developers.openai.com/siwc/token-sharing-open-source: "your open-source app can request permission to use the user's ChatGPT plan for eligible Responses API requests … The OAuth flow for OSS clients registers a user-defined agent during Sign in with ChatGPT. Before the first sign-in, choose and persist the required `ext_agent_host_id`."
  - https://help.openai.com/en/articles/20001542-using-your-chatgpt-plan-in-other-apps-and-sites: "Supported open-source tools remain available to all ChatGPT users."
  - Upstream Pi is listed as an open-source SIWC integration (secondary source: https://dbggr.dev/articles/claude-chatgpt-subscription-coding-tools/; the official partner list at https://learn.chatgpt.com/docs/sign-in-with-chatgpt was not fetched in full).
  - omp v19.2.1 instead uses **Codex CLI's static public OAuth client id** with `codex_cli_simplified_flow` [source] `packages/ai/src/registry/oauth/openai-codex.ts:12,140-148`; it has no `ext_agent_host_id` dynamic registration ([source] grep finds none). It does send `originator: omp` [source] `packages/catalog/src/wire/codex.ts:71`. So omp is not on OpenAI's sanctioned path, although OpenAI is the most permissive vendor. [inferred]
- **GitHub Copilot. Unclear.** https://github.blog/changelog/2026-01-16-github-copilot-now-supports-opencode/ announces official support for OpenCode "through a formal partnership". I found no equivalent statement for omp. [not verified]

**omp's own statement**: the README lists these providers as plain `oauth` logins with no terms warning. omp v19.2.1 states nothing in its docs about Anthropic's ban; providers.md only says "Google's account-policy warning is shown before sign-in" (for the Antigravity provider). [source] `README.md`, `docs/providers.md`

### Q6. Permission prompts

- **Default**: `tools.approvalMode` defaults to **`yolo`**: every tier runs without prompting except critical bash patterns, which have their own handling. [documented] `docs/approval-mode.md`
- **How a prompt surfaces over RPC** [verified] d, with `--approval-mode always-ask` and plain `--mode rpc` (no `--no-ui`):
  ```
  → {"type":"tool_execution_start","toolName":"mcp__gremlet_ping","toolCallId":"…","args":{}}
  → {"type":"extension_ui_request","id":"15e2cbd6fa3da3e4","method":"select","title":"Allow tool: mcp__gremlet_ping",
     "options":["Approve","Approve mcp__gremlet_ping for this session","Deny"]}
  ← {"type":"extension_ui_response","id":"15e2cbd6fa3da3e4","value":"Approve"}
  → {"type":"tool_execution_end",…,"isError":false}
  ```
  The prompt arrives *after* `tool_execution_start`. `custom:tool_approval_requested` and `tool_approval_resolved` entries are persisted, so another process reading the file can tell "blocked on approval" from "working". [documented] `docs/session.md`. Other answers: `{cancelled:true}` or `"Deny"`. For `always-ask-cached`, the options include file and folder grants stored in `<agentDir>/approval-cache.db`.
- **Other mechanisms**:
  - An extension (`-e gate.ts`) with `pi.on("tool_call", …)` returning `{block:true, reason}`, a revised `input`, or `additionalContext` (fails closed if the handler throws). [documented] `docs/hooks.md`
  - Static `tools.approval.<tool>` and `bash.patterns` in a `--config` overlay.
  - ACP `session/request_permission`.
  - omp has no sandbox: approval is not process or filesystem containment. [documented] `docs/approval-mode.md`
- **When nobody answers**:
  - The select carried no `timeout`, so the tool call waits for the host indefinitely. [verified] frame shape; [inferred] "indefinitely"
  - Dialogs that do carry `timeout` resolve to their default (`select` → undefined, i.e. not approved; `confirm` → false) and emit `{method:"cancel", targetId}`. [documented] `docs/rpc.md`
  - With `--no-ui`, print mode or inside subagents, a call that needs a prompt **fails closed** ("no interactive UI"). [documented] `docs/approval-mode.md`
  - An `abort` cancels a pending prompt. [documented]

## 4. Adapter notes for Gremlet

**Recommended process model**: one long-lived `omp --mode rpc` child per active team session (lead), driven over stdio. Use the generated Rust client `sdk/rust/omp-rpc` (vendor it; `publish=false`) or reimplement its framing: v2 negotiation, `rpc_chunk` reassembly, match responses by `id`. Spawn it in its own process group.

Launch template (each flag verified or documented as cited above):
```
env PI_CODING_AGENT_DIR=<worker>/omp/<member-id>/agent     # member-isolated auth, agents, plugins, usage caches
    GREMLET_MCP_TOKEN=<run token>                           # consumed by ${…} in the MCP config
omp --mode rpc
    --cwd <workspace>
    --session-dir <worker>/omp/sessions/<team>/<issue>      # host-keyed; no cwd-bucket dependence
    --model <provider/id> --thinking <level>
    --config <worker>/omp/<team>/overlay.yml                # mcp.shared:false, tools.commands:false, tools.approval…, task.disabledAgents…
    -e <worker>/omp/<team>/ext                               # ext/agents/*.md = roster; ext/*.ts = optional permission gate
    --append-system-prompt <worker>/omp/<team>/append.md
    --approval-mode <mode>
    [--resume <session id>]
```

| Operation | Implementation |
|---|---|
| start | Spawn as above, wait for `ready`, send `negotiate_protocol` v2, `set_event_filter {events:null, messageUpdates:"delta"}` and `set_subagent_subscription {level:"events"}`, then `prompt`. Read `sessionId`/`sessionFile` from `get_state` after the first `prompt_result`. |
| resume | `--session-dir <dir> --resume <id>` at spawn, or `open_session {sessionDir}` / `switch_session {sessionPath}` on a warm process. Pass `provider`+`modelId` if the stored model may be unavailable. |
| deliver message | Idle: `prompt {message}`. Busy: `prompt {streamingBehavior:"steer"\|"followUp"}`, or `steer` / `follow_up`. |
| steer | `steer` (lands at the next step; long foreground tools get backgrounded unless `set_interrupt_mode {mode:"wait"}`). Never steer an idle session: it starts a run. |
| interrupt | `abort`. Use `abort_and_restore_queue` to get queued user text back. |
| queue after run | `follow_up`; show `queue_update`; `remove_queued_message` to cancel. |
| stream events | Map `message_update` deltas (text/thinking/toolcall) by `messageId`+`contentIndex`; treat `message_end` as authoritative. Tools: `tool_execution_*`. Lifecycle: `turn_*`, `agent_*`. Completion: `prompt_result`; quiescence: `session_settled`. |
| usage | Sum `message_end.message.usage` per prompt for assistant messages, including subagent `subagent_event` messages or `subagent_progress.progress.{tokens,cost}`. Session totals: `get_session_stats`. |
| end reason | `prompt_result.status` (+`error.{httpStatus,retryable,code}`) and the last assistant `stopReason`. |
| session export | Watch the session dir. Ship `<file>.jsonl`, its artifacts dir and referenced blobs, or simply `omp session pack <file> <tar>` after the process exits (pack refuses while a live process holds the lease). |
| session import | `PI_CODING_AGENT_DIR=<member dir> omp session unpack <tar> --cwd <new workspace>` lands it under `<member dir>/sessions/<bucket>/`. Either move it into Gremlet's `--session-dir`, or pass that bucket as `--session-dir`. Mark the old worker's copy with `omp session moved <file> --to <worker>`. Expect the "arrived" notice entry and a stale `parentSession` in subagent files. |
| roster sync | Write `ext/agents/<name>.md` per roster entry: `name`, `description`, `tools`, `model`, `thinking-level`, `spawns`, `blocking`; body = instructions. Prefix names (`g-<name>`) because project and user agents with the same name win. Disable unwanted bundled agents with `task.disabledAgents`. Attribute work via `subagent_lifecycle {id, agent, parentToolCallId, sessionFile}`; read full transcripts with `get_subagent_messages {subagentId, fromByte}` or straight from `<artifacts>/<AgentId>.jsonl`. |
| MCP injection | Preferred: RPC `set_host_tools` (Gremlet tools served over the same stdio, no MCP process). If it must be MCP: `--plugin-dir <private 0700 dir>` with `plugin.json`+`mcp.json` (secret written literally into that dir), or a workspace `.omp/mcp.json` with `${GREMLET_MCP_TOKEN}` (visible to the agent and the repo). Always set `mcp.shared:false` and `tools.commands:false`. |
| permission bridge | Run `--mode rpc` without `--no-ui` and a non-yolo `--approval-mode`. Forward `extension_ui_request` `select` frames titled `Allow tool: …` to the platform and answer `extension_ui_response {id, value}` with one of `options`. Apply a host-side timeout (omp sets none) by answering `"Deny"`. For finer control, add a `tool_call` extension. Subagents cannot ask: restrict them with `tools:` and deny policies. |
| account selection | One agent dir per member (`PI_CODING_AGENT_DIR` or `OMP_PROFILE`). Login is done by the member in a worker terminal: `PI_CODING_AGENT_DIR=<dir> omp login <provider>`. Detect who is signed in with `PI_CODING_AGENT_DIR=<dir> omp usage accounts` (or read `identity_key` read-only). Never share one agent dir between members (omp rotates accounts inside it). |
| limit detection | Before or between runs: `omp usage --json` (`limits[].status`, `window.resetsAt`, `amount.usedFraction`). During runs: `auto_retry_start`, `prompt_result.error.httpStatus` (429) and `get_state.usageLimit` (Claude). Consider `--max-cost`. |

**PRD requirements this harness cannot fully meet, and the nearest alternative**:
- **Risk mitigation "official CLI + official login" (AGT-4/AGT-17)**: cannot be met.
  - omp is a third-party client. Anthropic forbids this path, and omp spoofs Claude Code. Google forbids it outright.
  - Nearest: run omp only with API keys (Anthropic Console, Gemini API, OpenAI API) or with OpenAI ChatGPT login, where the vendor permits open-source tools. Note that omp uses Codex CLI's client id rather than SIWC registration.
  - Gremlet should disable `anthropic`, `google-gemini-cli` and `google-antigravity` OAuth providers in the overlay (`disabledProviders`).
- **AGT-18 inline per-session roster**: no inline flag. Nearest: a per-process `-e <dir>/agents/*.md`, with name prefixes and member-isolated agent dirs.
- **AGT-5/MCP-2 per-session MCP without workspace files or global config**: no CLI flag. Nearest: RPC host tools, `--plugin-dir`, or ACP `mcpServers`.
- **RUN-10 reasoning visibility**: only what the provider returns as thinking or summaries. Encrypted reasoning is opaque. A subagent's reasoning is in its transcript only when emitted.
- **AGT-8/WRK-12 restore on another OS or home**: pack/unpack covers path changes on one machine. Cross-OS, cross-home and cross-account (credential pin, encrypted reasoning) are untested.
- **AGT-10 limit state as events**: there is no limit event. Poll `omp usage --json` and `get_state.usageLimit`.
- **AGT-11 approval timeout**: no protocol-level timeout. Gremlet must time out and answer "Deny".
- **Isolation**: the per-OS-user omp daemon, session leases in `~/.omp/run`, logs and auto-loaded user extensions and plugins are shared unless a dedicated agent dir and profile are used. The daemon and run dir are shared even then. [documented]

## 5. What I could not verify, and why

- Subscription login, headless or device flow, and second-account coexistence: the rules forbid signing in or out.
- Anthropic, Google and Copilot behaviour: I did not use the Anthropic login. omp sends Claude Code's User-Agent, and Anthropic has banned accounts for exactly that. No Google or Copilot credentials exist here.
- Reasoning (`thinking_*`) events: none were emitted at `--thinking low` on trivial prompts. Recorded from source.
- Process killed mid-turn and `--restore`: no turn budget left. Recorded from docs.
- Follow-up delivery after a run: the f1 run ended before the queued follow-up ran (see probe log).
- Parallel and nested subagents, `steer_subagent`, `cancel_subagent`: turn budget.
- HTTP MCP with headers, `--plugin-dir` MCP, and ACP `mcpServers`: turn budget.
- True cross-machine restore (another OS, home or account): only one machine and one Codex account.
- What `--config` overlays may contain for MCP servers: not found in the docs.
- The official SIWC partner list: not fetched in full.

## 6. Probe log

**Paid turns** (8 of 8). All used model `openai-codex/gpt-6-luna` with `--thinking low` (ChatGPT plan login), cwd inside scratch, via `python3 rpcdrive.py steps-<x>.json out/<x> <proj> -- --mode rpc …`. Cost is omp's API-equivalent figure.

| # | Probe | Purpose | Prompt | Requests | Tokens | Cost |
|---|---|---|---|---|---|---|
| 1 | a | Headless start, event schema | `Reply with the single word OK` | 1 | 9,543 | $0.00096 |
| 2 | b | Resume by id (`--session-dir sessA --resume 01a22df8`) | recall previous word | 1 | 9,570 | $0.00012 |
| 3 | c | Cross-path restore after pack/unpack | word + cwd | 1 | 9,838 | $0.00014 |
| 4 | d | Per-session MCP and approval (`--config overlay-d.yml --approval-mode always-ask`) | call `mcp__gremlet_ping` | 2 | 25,906 | $0.00145 |
| 5 | e | Project subagent `echoer` | run echoer via task | 4 lead + 1 subagent | 39,142 + 5,065 | $0.00138 + $0.00051 |
| 6 | f1 | Steer and follow-up (failed design) | `sleep 12 .` | 3 | 19,252 | $0.00110 |
| 7 | f2 p1 | Steer mid-tool | `sleep 15` + steer | 6 (both f2 prompts) | 49,170 (both) | $0.00246 (both) |
| 8 | f2 p2 | Abort mid-tool, same process | `sleep 40` + abort | (with 7) | (with 7) | (with 7) |

About f1: the model ran `sleep 12 .` (the trailing dot came from my prompt), which failed instantly, so the turn ended before the steer arrived. The steer and follow-up then started a run on the idle session, and closing stdin aborted that run (zero tokens).

**No-turn runs**:
- `--help` for all subcommands; `omp models openai-codex`
- `omp session pack` / `unpack` (unpack with `PI_CODING_AGENT_DIR=<scratch>/agentB`)
- c2: raw copy resumed with `get_state`/`get_messages` only
- g ×3: roster injection via `-e`, `--plugin-dir` and none, `get_state` only, `--no-session`
- `omp usage --json --redact` and `omp usage accounts` (network fetch of usage, no model call)
- read-only `sqlite3 …?mode=ro` schema queries on `agent.db` and `history.db`

**Files created outside scratch and removed** (30; the list is in `oh-my-pi-scratch/removed-outside-scratch.txt`):
- `~/.omp/agent/custom-session-files/{30d7f88,351b733,3fd782b,9d5701e,a9a9f42,ef6bb3e,ff680cc}`: markers that pointed at my scratch session files.
- `~/.omp/run/session-owners/{01a22df8-…, 01a22df9-f934-…, 01a22dfa-4c49-…, 01a22dfa-5acc-…, 01a22dfa-d09c-…, 01a22dfb-3420-…}.lock`: leases of my sessions.
- `~/.omp/logs/omp.2026-11-30.{7192,7360,11077,11756,12510,12859,13829,15100,15579,15627,16560,17358,17492,18235,21034,21041,21113}.log`: my processes. 15627 and 17492 were the omp daemon that hosted MCP during probes e and f; it exited by itself.

After deletion, a fresh listing shows no new files under `~/.omp` besides the owner's own.

**Owner files modified in place (not reversible without writing into them)**. These are SQLite stores that every omp invocation writes, `--help` included:
- `~/.omp/agent/agent.db` (+`-wal`/`-shm`): usage cache and history, model_usage rows, an OAuth token refresh logged at 20:38 during `omp models`.
- `~/.omp/agent/models.db` (model catalog refresh).
- `skill-descriptions.db-shm`, `history.db-shm` (no history rows added: 0 rows with a scratch cwd).
- `~/.omp/cache/legacy-pi-extension-cache.db-*`.
- `~/.omp/run/daemon/modules/mcp/cache.db` (+wal/shm): now caches my test server's tool list.

No blobs were added. No owner session file was touched. No config was changed. No login or logout was run.

**Scratch** (kept for the implementer): `oh-my-pi-scratch/` holds sessions `sessA`–`sessF2`, `agentB/`, `projA`–`projG`, `out/` (raw frames), `repo/` (source at v19.2.1), `help/`, `mcp_server.py`, `rpcdrive.py`, `overlay-d.yml`, `extroot/`, `plugroot/`. `out/usage.json` and `out/accounts.txt` contain account emails and ids, so delete them before sharing the folder.
