# Harness research: Claude Code (Anthropic)

> One of three evidence reports behind [harness-capabilities.md](harness-capabilities.md), written on 2026-11-30. Paths under `~/.capy/work/gremlet-research/` name the research scratch directory with the probe scripts and raw event streams; it is not part of the repository. Account identifiers, plan names, and machine-specific names have been removed.

Researched 2026-11-30 on the research Mac (macOS arm64, Darwin 24.6.0). Scratch: `~/.capy/work/gremlet-research/claude-code-scratch` (probe scripts, raw streams, CLI help, downloaded docs).

**Read this first.** The installed CLI is **not signed in**. `claude auth status --text` prints `Login: Expired — log in again` / `Not logged in`, and the bundle code behind that row fires only when `refreshKnownDead` is true, meaning the refresh token is dead. So **zero paid turns were run** and nothing was signed in. Every hands-on check below ran the **real, unmodified CLI 2.1.286** against a **local mock of the Anthropic Messages API** (`ANTHROPIC_BASE_URL=http://127.0.0.1:18765`, a dummy `ANTHROPIC_API_KEY`, `CLAUDE_CONFIG_DIR` inside scratch). That setup exercises the harness's own code paths for real: event stream, transcript storage, resume and relocation, MCP, subagents, control protocol, interrupt, steering, permission prompts, retries. The model's replies are scripted, so anything that depends on real Anthropic servers is marked [not verified]: subscription rate-limit headers, thinking-signature checks, OAuth.

Labels: **[verified]** means I ran it here against the mock, and the probe is named (§6). **[documented]** carries a URL, all read 2026-11-30. **[source]** means the strings of the installed binary `~/.local/share/claude/versions/2.1.286`. Claude Code is closed source, and the shipped binary is a Bun-compiled bundle whose JS can be read with `strings`. Then **[inferred]** and **[not verified]**.

---

## 1. Versions and sources

- Installed: `claude --version` → `2.1.286 (Claude Code)`. `~/.local/bin/claude` → symlink to `~/.local/share/claude/versions/2.1.286`, a Mach-O arm64 executable of 225 MB [verified].
- Source: not open source. No repo or tag exists. Evidence marked [source] comes from `strings` of the installed binary (`scratch/binary-strings.txt`, searched with `scratch/grepctx.py`).
- Docs (accessed 2026-11-30; raw markdown via `<url>.md`, copies in `scratch/docs/`):
  - https://code.claude.com/docs/en/headless, /cli-reference, /sessions, /sub-agents, /mcp, /settings, /permissions, /authentication, /legal-and-compliance, /costs, /env-vars, /memory, /hooks, /agent-teams
  - https://code.claude.com/docs/en/agent-sdk/typescript, /agent-sdk/streaming-vs-single-mode, /agent-sdk/sessions, /agent-sdk/session-storage, /agent-sdk/permissions, /agent-sdk/user-input, /agent-sdk/subagents, /agent-sdk/cost-tracking
  - https://www.anthropic.com/legal/consumer-terms (page says "Effective Oct 8, 2025")
- The docs are slightly ahead of the installed build. They mention features from v2.1.290 to v2.1.319, such as `loginExpiresAt` and `autoCompactWindow`, that 2.1.286 lacks. Version-gated claims below say so.
- CLI help captured in `scratch/help/*.txt`: `claude --help`, `auth`, `auth login`, `auth status`, `mcp`, `mcp add`, `mcp add-json`, `mcp serve`, `mcp list`, `setup-token`, `agents`, `plugin`, `project`, `project purge`, `import`, `doctor`, `install`, `update`.

## 2. Capability matrix

| Capability | Supported? | How | Evidence | Caveats |
|---|---|---|---|---|
| Headless start | yes | `claude -p --output-format stream-json --verbose` (+ `--input-format stream-json`) | [verified] a | `-p` skips the workspace-trust dialog and silently ignores invalid settings files (help) |
| Structured event stream | yes | NDJSON on stdout: `system`, `stream_event`, `assistant`, `user`, `result`, `control_request` / `control_response` | [verified] a, e1, f | "The entry format is internal" and changes per release [documented sessions] |
| Text deltas | yes | `--include-partial-messages` → `stream_event` `content_block_delta` / `text_delta` | [verified] a | Partial events are main-session only (`parent_tool_use_id` null) [documented agent-sdk/typescript] |
| Reasoning events | yes | `thinking_delta`, `signature_delta`; `thinking` blocks in `assistant`; `system/thinking_tokens` | [verified] a | Real-model thinking may be summarized or redacted by the API [not verified] |
| Tool call + result events | yes | `assistant` with `tool_use`; `user` with `tool_result` + structured `tool_use_result` | [verified] d2 | `input_json_delta` streams the input with partial messages |
| Resume by id | yes | `--resume <uuid>`; `--session-id <uuid>` to choose the id at start | [verified] b, c3 | Unknown id: exit 1, `No conversation found with session ID: …` [verified] c2b |
| Long-lived process across turns | yes | `--input-format stream-json`: write `user` lines; each turn emits `system/init` … `result` | [verified] f (7 turns, 1 process) | |
| Interrupt | yes | control_request `{"subtype":"interrupt"}` | [verified] f | Result `error_during_execution`, `terminal_reason:"aborted_streaming"` |
| Steer mid-turn | partial | `user` line with `priority:"now"` + `origin:{kind:"human"}`, or default `next` | [verified] f, [documented] | Lands at the next model call after the running tool finishes. Never enters a model call that is already streaming |
| Queue after turn | yes | `user` line with `priority:"later"` | [verified] f | |
| Stop reason | yes | `result.subtype`, `is_error`, `stop_reason`, `terminal_reason`, `api_error_status` | [verified] | Seen: `completed`, `aborted_streaming`, `aborted_tools`, `api_error` |
| Usage per turn | yes | `result.usage` (per turn); `assistant.message.usage` | [verified] | `result.modelUsage` is cumulative per process |
| Cost | yes | `result.total_cost_usd`, `modelUsage[m].costUSD` (`costBasis:"list"`); control `get_usage` / `get_session_cost` | [verified] | Client-side list-price estimate, cumulative; notional for subscriptions [documented costs] |
| Session file location | yes | `$CLAUDE_CONFIG_DIR/projects/<proj>/<sid>.jsonl` (default root `~/.claude`) | [verified] | Some side stores live outside the root (§3.2) |
| Session relocation via env/flag | yes | `CLAUDE_CONFIG_DIR`; `CLAUDE_CODE_PROJECT_DIR_NAME` (1–64 chars of `[A-Za-z0-9_-]`, needs `CLAUDE_CONFIG_DIR`) | [verified] c3 | `/tmp` and `~/Library/Caches` stores do not move |
| Resume under another cwd | yes | Every project dir in the config root is searched by id | [verified] c1, c2, c3 | The old recorded system prompt (with old absolute paths) is reused unless you pass `--system-prompt-snapshot off` or start with `--exclude-dynamic-system-prompt-sections` [verified] |
| Resume on another machine | yes | Copy `<sid>.jsonl` (+ `<sid>/subagents/`) into any `projects/<dir>/` of the target root | [verified] c2 (new root, new HOME, new cwd) | API acceptance of moved thinking signatures [not verified] |
| Subagent definition per project | yes | `.claude/agents/*.md`, scanned from cwd up to the repo root | [verified] e1 | Ancestor `.claude/` dirs are also scanned |
| Subagent definition per session (inline) | yes | `--agents '<json>'`, or with `-p` a file path | [verified] e1 | Priority 2, below managed |
| Per-subagent model | yes | `model` field | [verified] e1: subagent requested `claude-sonnet-5-5`, lead `claude-haiku-4-5-20251001` | |
| Per-subagent tool limits | yes | `tools`, `disallowedTools`, `mcpServers`, `permissionMode` | [verified] e1: subagent request carried only `mcp__probe__ping` | Background subagents lose most built-in tools [documented sub-agents] |
| Subagent events in parent stream | yes | `system` `task_started`, `task_progress`, `task_updated`, `task_notification`, `background_tasks_changed`; subagent messages carry `parent_tool_use_id` | [verified] e1 | A background result arrives as a new turn |
| Subagent transcript stored | yes | `projects/<proj>/<sid>/subagents/agent-<agentId>.jsonl` + `.meta.json` | [verified] e1 | Complete: thinking, tool_use, tool_result, attachments |
| Parallel subagents | yes | Several `Agent` tool_use blocks in one message; background by default | [verified] par (2 concurrent) | |
| Nested subagents | yes | Up to 3 layers; `CLAUDE_CODE_MAX_SUBAGENT_SPAWN_DEPTH` | [documented] sub-agents | Not exercised |
| MCP per session (stdio) | yes | `--mcp-config <file-or-json> --strict-mcp-config` | [verified] d2 | MCP calls need an allow rule or a prompt answer |
| MCP per session (HTTP + headers) | yes | `{"type":"http","url":…,"headers":{…}}` | [verified] d3: header on every request | MCP logs go to `~/Library/Caches/claude-cli-nodejs/` |
| Built-in tool disable | yes | `--tools ""` or `--tools "Read,Edit"`, `--disallowedTools`, `--restricted` | [documented] help | Not exercised |
| Permission modes | yes | `--permission-mode` `acceptEdits` / `auto` / `bypassPermissions` / `manual` (= `default`) / `dontAsk` / `plan` | [verified] | With no flag, the mode drifted from `default` to `auto` after the first run [verified]. Always pass it |
| Programmatic permission answers | yes | `--permission-prompt-tool stdio` + `can_use_tool` control requests; or an MCP tool; or a `PermissionRequest` hook | [verified] perm | An unanswered request blocks the turn |
| System prompt append per session | yes | `--append-system-prompt[-file]`, `--system-prompt[-file]`, `--append-subagent-system-prompt[-file]` | [documented] help, cli-reference | Recorded once per conversation under the default `--system-prompt-snapshot on` |
| Instruction files | yes | `CLAUDE.md`, `CLAUDE.local.md`, `.claude/rules/*.md`; `AGENTS.md` (≥2.1.277, only when no CLAUDE.md) | [documented] memory; [verified] rules loaded | Ancestor dirs are walked; `~/.claude/rules` loads as "Project" when cwd is under `$HOME` |
| Model selection | yes | `--model <alias or id>`, `--fallback-model`; control `set_model` | [verified] `--model haiku` → `claude-haiku-4-5-20251001` | Resume keeps the session's model unless `--model` is given [documented sessions] |
| Reasoning effort | yes | `--effort low/medium/high/xhigh/max`; subagent `effort`; `CLAUDE_CODE_EFFORT_LEVEL` | [verified] subagent `effort: low` → `output_config.effort:"low"` | Session-level `--effort` not exercised |
| Subscription login headless | partial | `claude auth login` (browser URL + "Paste code here if prompted"); `claude setup-token` (1-year token) | [documented] authentication | Needs a browser somewhere. Not run (rules) |
| Credential location | yes | macOS Keychain generic password `Claude Code-credentials` (+ suffix per config root); fallback `<root>/.credentials.json` mode 0600 (default on Linux) | [verified] item names only; [documented] | Never read |
| Multiple accounts via config root | yes | One `CLAUDE_CONFIG_DIR` per member | [documented]; [verified] relocation, plus a second Keychain item exists here | Console sign-ins without an API key are not kept apart [documented] |
| API key fallback | yes | `ANTHROPIC_API_KEY` (always used under `-p`), `ANTHROPIC_AUTH_TOKEN`, `apiKeyHelper` | [verified] `init.apiKeySource:"ANTHROPIC_API_KEY"` | An env key outranks OAuth [documented] |
| Signed-in identity query | yes | `claude auth status --json` (exit 0/1); `initialize` → `account`; `<root>/.claude.json` → `oauthAccount` | [verified] keys; [source] logged-in fields | Costs no turn |
| Rate-limit / limit-window reporting | partial | `rate_limit_event` (subscription only), `system/api_retry`, assistant `error:"rate_limit"`, `get_usage` → `rate_limits` | [verified] 429 path with API key; [documented] + [source] event | No `rate_limit_event` under API-key auth [verified] |
| Terms allow automated use of subscription | partial | The member signs in to the **unmodified** binary through Anthropic's flow; a third party must not handle the tokens | [documented] legal-and-compliance, consumer terms | Consumer terms forbid "automated or non-human" access unless explicitly permitted (§3.5) |

## 3. Findings

### 3.1 Programmatic control

**Ways to drive it without a TUI.** `claude -p "<prompt>"` with `--output-format text/json/stream-json` is one-shot [documented help]. Adding `--input-format stream-json` makes the process long-lived: it reads NDJSON `user` messages and `control_request`s on stdin [verified f]. This stdin/stdout control protocol is what the Agent SDKs (TS `@anthropic-ai/claude-agent-sdk`, Python `claude_agent_sdk`) speak [documented agent-sdk/overview]. Other surfaces exist: background sessions (`--bg`, `claude agents --json`, `attach`, `logs`, `stop`), `claude mcp serve` (exposes Claude Code's tools as MCP, with no agent loop), Remote Control and cloud sessions [help]. None beats stream-json for an embedding host [inferred].

**Recommended launch** (each flag verified unless noted; `--setting-sources` comes from help only):
```
CLAUDE_CONFIG_DIR=<member root> CLAUDE_CODE_PROJECT_DIR_NAME=<session key> \
claude -p --input-format stream-json --output-format stream-json --verbose \
  --include-partial-messages --permission-mode default --permission-prompt-tool stdio \
  --model <m> [--effort <e>] --mcp-config '<json>' --strict-mcp-config \
  --agents '<json>' --system-prompt-snapshot off [--setting-sources project,local] \
  (--session-id <uuid> | --resume <uuid>)
```

**Event schema** (redacted; full raw streams in `scratch/*-stream.jsonl`):
- `system/init` is emitted at the start of **every turn**. Keys: `cwd, session_id, tools[], mcp_servers[{name,status,source}], model, permissionMode, slash_commands, apiKeySource, claude_code_version, output_style, agents[], skills, plugins, capabilities[], memory_paths{auto}, messaging_socket_path, fast_mode_state, uuid`. Capabilities seen: `interrupt_receipt_v1, interrupt_cancel_queued_v1, msg_lifecycle_v1, sdk_mcp_tools_list_changed, sdk_mcp_manifests, mcp_read_resource_v1, mcp_tool_ui_meta_v1, ui_surface_v1` [verified a].
- `{"type":"system","subtype":"status","status":"requesting"}` and `{"type":"system","subtype":"thinking_tokens","estimated_tokens":8,"estimated_tokens_delta":6}` [verified].
- Partial stream, e.g. `{"type":"stream_event","event":{"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"OK"}},"session_id":"<sid>","parent_tool_use_id":null,"uuid":"…"}`. Event types: `message_start` (with `ttft_ms`), `content_block_start` (`thinking`, `text`, `tool_use`), `content_block_delta` (`thinking_delta`, `signature_delta`, `text_delta`, `input_json_delta`), `content_block_stop`, `message_delta` (`stop_reason`, `usage.output_tokens`), `message_stop` [verified a].
- Complete blocks come as **one `assistant` line per content block**, sharing `message.id`: `{"type":"assistant","message":{"id":"msg_…","model":"…","content":[{"type":"thinking","thinking":"…","signature":"<opaque>"}],"usage":{…}},"parent_tool_use_id":null,"session_id":"<sid>","uuid":"…","timestamp":"…"}`. MCP tool uses add `tool_use_meta:[{id,display_name,server_display_name}]` [verified].
- Tool result: `{"type":"user","message":{"role":"user","content":[{"tool_use_id":"toolu_…","type":"tool_result","content":[{"type":"text","text":"PONG-FROM-PROBE-MCP"}]}]},"parent_tool_use_id":null,"tool_use_result":[…]}`. For Bash, `tool_use_result` is `{stdout,stderr,interrupted,isImage,noOutputExpected}` [verified d2, f].
- Turn end: `{"type":"result","subtype":"success","is_error":false,"stop_reason":"end_turn","terminal_reason":"completed","num_turns":1,"result":"OK","total_cost_usd":0.0001495,"usage":{"input_tokens":100,"cache_creation_input_tokens":10,"cache_read_input_tokens":20,"output_tokens":7,"output_tokens_details":{"thinking_tokens":0},…},"modelUsage":{"claude-haiku-4-5-20251001":{"inputTokens":100,"outputTokens":7,"cacheReadInputTokens":20,"cacheCreationInputTokens":10,"costUSD":0.0001495,"contextWindow":200000,"maxOutputTokens":32000,"canonicalModel":"claude-haiku-4-5","provider":"firstParty","costBasis":"list"}},"permission_denials":[],"subagent_stats":{…},"api_error_status":null,"duration_ms":66,"duration_api_ms":13,"queued_turn_count":0,"result_index":0}` [verified a].
- API errors [verified rl]: up to 10 lines of `{"type":"system","subtype":"api_retry","attempt":1,"max_retries":10,"retry_delay_ms":1000,"error_status":429,"error":"rate_limit"}` (about 3 min in total). Then a synthetic `assistant` with `message.model:"<synthetic>"`, top-level `"error":"rate_limit","is_api_error_message":true` and text `API Error: Request rejected (429) · …`. Then `result` with `subtype:"success"` but **`is_error:true`**, `api_error_status:429`, `terminal_reason:"api_error"`. The assistant `error` enum is `authentication_failed, oauth_org_not_allowed, account_on_hold, billing_error, rate_limit, overloaded, invalid_request, model_not_found, server_error, max_output_tokens, cloud_credential_error, unknown` [documented agent-sdk/typescript].
- Startup error, e.g. an unknown resume id: `{"type":"result","subtype":"error_during_execution","errors":["No conversation found with session ID: …"]}`, exit 1 [verified c2b].
- Subagent events: §3.3. Permission events: §3.6.

**Start and resume.** `--session-id <uuid>` pins the id at start [verified c3a]. `--resume <uuid>` continues under the **same** id and appends to the same file [verified b]. `--fork-session` copies to a new id, and `--continue` picks the newest session in the cwd [help]. Launch flags are **not** restored on resume: `--mcp-config`, `--plugin-dir`, `--add-dir`, `--settings`, `--fallback-model`, `--tools`, `--allowedTools`, `--disallowedTools` must be passed again [documented sessions#flags-to-pass-again]. I also re-passed `--agents` every time.

**Interrupt** [verified f]. Send `{"type":"control_request","request_id":"int-1","request":{"subtype":"interrupt"}}`. The CLI replies `{"type":"control_response","response":{"subtype":"success","request_id":"int-1","response":{"still_queued":[]}}}`, then the partial `assistant` with `"aborted":true`, then a synthetic `user` `[Request interrupted by user]`, then `result` `{"subtype":"error_during_execution","is_error":true,"stop_reason":null,"terminal_reason":"aborted_streaming"}`. The process stays up for the next message. Adding `"cancel_queued":true` also drops queued messages (capability `interrupt_cancel_queued_v1`) [documented].

**Steer versus queue.** The input line is `{"type":"user","message":{"role":"user","content":"…"},"parent_tool_use_id":null,"priority":"now"|"next"|"later","origin":{"kind":"human"}}` [documented agent-sdk/typescript, SDKUserMessage].
- **`next` or no priority, sent while the model was only streaming text:** it did not join the running turn. It ran as its own turn after the first `result` [verified f]. Docs: while tools run, Claude reads it "in the same turn, as soon as the tool calls it is running finish" [documented].
- **`now` + `origin.kind:"human"`, sent during a 20-second Bash:** Bash was **not** moved to the background and ran to the end. The turn then closed with `{"stop_reason":"tool_use","terminal_reason":"aborted_tools"}`, and the next turn's first API request carried `[tool_result, "<steer text>"]` in one user message [verified f, mock request log]. So the message is delivered after the current step without losing the tool result, which meets RUN-5 "steer" at step granularity. Docs say `now` without the human origin interrupts the turn [documented].
- **`later`:** held until the turn ended, then run as a new turn [verified f].
- **`shouldQuery:false`:** appends context without starting a turn [documented].

**Process model.** Under stream-json input the process is long-lived; one process served 7 turns [verified f]. One-shot `-p` does not exit at the first `result` while background subagents run. It emitted a second `system/init` + `result` when they finished, then exited [verified e1].

**Killed mid-turn** [verified kill: SIGKILL 5 s into a streaming reply]. The transcript kept the user prompt and its attachments but **none** of the in-flight assistant output. On `--resume` the CLI wrote a synthetic assistant entry `No response requested.` to repair the dangling prompt, then answered the new prompt normally. A tool that was running is not rerun on resume [documented sessions]. The killed process left its `/tmp/cc-socks/<pid>.sock` behind.

**Other control requests** found in the bundle [source; `subtype:"…"` strings]: `initialize, interrupt, can_use_tool, set_permission_mode, set_model, set_max_thinking_tokens, mcp_set_servers, mcp_status, mcp_reconnect, mcp_toggle, get_usage, get_status, get_session_cost, get_context_usage, rewind_files, stop_task, cancel_async_message, end_session, export_conversation, set_cwd, apply_flag_settings, update_settings, hook_callback, elicitation`, among others. Verified responses: `initialize` → `{account{tokenSource,apiKeySource,apiProvider}, agents, commands, models, current_permission_mode, capabilities, pid, session_state, …}`. `get_usage`, `get_status`, `get_session_cost` and `get_context_usage` all answer without a turn (§3.5) [verified f].

### 3.2 Session storage

**Layout.** Config root `C` = `$CLAUDE_CONFIG_DIR`, default `~/.claude` [verified unless noted]:
```
C/.claude.json                     global state; default location is ~/.claude.json (OUTSIDE ~/.claude), inside C when CLAUDE_CONFIG_DIR is set
C/backups/.claude.json.backup.<ms>
C/projects/<proj>/<sid>.jsonl      main transcript, mode 0600
C/projects/<proj>/<sid>/subagents/agent-<agentId>.jsonl
C/projects/<proj>/<sid>/subagents/agent-<agentId>.meta.json
C/projects/<proj>/memory/          auto memory
C/sessions/ C/file-history/<sid>/<hash>@v<n> C/tasks/ C/todos/ C/session-env/<sid>/ C/shell-snapshots/ C/paste-cache/ C/plans/
                                   (seen in the owner's ~/.claude; -p probes did not create them)
outside C, NOT relocated by CLAUDE_CONFIG_DIR:
/private/tmp/claude-<uid>/<enc-cwd>/<sid>/tasks/<taskId>.output        background task output
/private/tmp/claude-<uid>/fswatch-probe-*                              one per process start
/tmp/cc-socks/<pid>.sock                                               per-process socket (init.messaging_socket_path)
~/Library/Caches/claude-cli-nodejs/<enc-cwd>/mcp-logs-<server>/*.jsonl MCP logs (macOS)
~/.local/state/claude/locks/
```
No session sqlite exists. The only `.db` files under `~/.claude` belong to a user skill [verified `find`].

**Key.** By default `<proj>` is the absolute cwd with every non-alphanumeric character replaced by `-` [verified]. Example: `~/.capy/work/…/projA` → `-Users-<user>--capy-work-…-projA`. Names over 200 characters are truncated and hashed [documented sessions]. When `CLAUDE_CODE_PROJECT_DIR_NAME` is set together with `CLAUDE_CONFIG_DIR` (≥2.1.234), `<proj>` is exactly that name [verified c3: `cfgC/projects/team-x/`]. The file name is the session UUID.

**Format.** JSONL [verified]. Line `type` ∈ `user, assistant, attachment, system, queue-operation, last-prompt, cost-state, atis-latch, mode, permission-mode, file-history-snapshot`.
- Message lines carry `parentUuid, isSidechain, uuid, timestamp, sessionId, cwd, version, gitBranch, entrypoint ("sdk-cli"), userType, message{…API message…}`.
- User lines add `promptId, promptSource, turnOrigin, permissionMode`. Assistant lines add `requestId, apiBlockIndex, perTurnEffort`. Tool results add `toolUseResult, sourceToolAssistantUUID`.
- Attachment subtypes seen: `environment` (absolute cwd, platform, shell, OS), `model`, `agent_listing_delta`, `skill_listing`, `instructions` (paths of loaded instruction files), `session_context`, `date`, `remote_session_change`, `prompt_snapshot` (**the full rendered system prompt**), `total_tokens_reminder`, `auto_mode`.
- `cost-state` holds cumulative cost and per-model usage. Thinking blocks are stored with their `signature`.

**Cross-path and cross-machine restore** (the key test; all [verified]):
1. **c1, same config root, other cwd.** `cd projB && claude -p --resume <sid> …` worked without copying anything. Lookup checks the current project dir first, then every other project dir, and resolves only when exactly one other copy exists [documented sessions]. The CLI kept appending to the **original** `projects/-…-projA/<sid>.jsonl` and injected `# Environment update - Primary working directory: …/projB (was …/projA)` into the next user message.
2. **c2, new config root, new `HOME`, new cwd.** `cp <sid>.jsonl cfgB/projects/some-arbitrary-name/`, then `HOME=…/fakehome CLAUDE_CONFIG_DIR=…/cfgB claude -p --resume <sid>` from `projC` worked. The directory name under `projects/` does not matter for `--resume <id>`.
3. **c3, path-independent layout.** Start with `CLAUDE_CONFIG_DIR=cfgC CLAUDE_CODE_PROJECT_DIR_NAME=team-x --session-id <sid>` in projA. Copy with `cp -R cfgC/projects/team-x cfgD/projects/`. Resume with `CLAUDE_CONFIG_DIR=cfgD CLAUDE_CODE_PROJECT_DIR_NAME=team-x` from projD under another HOME. That worked, and memory resolved to `cfgD/projects/team-x/memory/`.

**What breaks when a session moves:**
- **The recorded system prompt (the important one).** With the default `--system-prompt-snapshot on`, the first request's system prompt is stored in a `prompt_snapshot` attachment and reused verbatim on every resume, "even when a later launch passes different text, until the conversation is compacted" [help]. On cfgD the API request still contained the **old** absolute auto-memory path `…/cfgC/projects/team-x/memory/` [verified, mock log `sys_paths`]. Two fixes, both verified:
  - Pass `--system-prompt-snapshot off` on **every** resume. The resumed request then carried `…/cfgD/…`, and the next run without the flag fell back to the old snapshot.
  - Or start sessions with `--exclude-dynamic-system-prompt-sections`. The system prompt then held no absolute paths; they move into the first user message.
  The same mechanism freezes `--append-system-prompt` text, so changing per-run system text also needs snapshot off [help; inferred].
- **Absolute paths inside history** stay as written: the `environment` attachment, `cwd` on every line, tool inputs and results. Nothing rewrites them. The model is told the new cwd by an "Environment update" notice [verified].
- **Subagent transcripts** in `<sid>/subagents/` must travel too. Otherwise resuming an old subagent (SendMessage to its agentId) loses its context [inferred, consistent with documented session-storage: "If undefined, only the main transcript is restored"].
- **Side stores that do not travel:** `file-history/<sid>` checkpoints (when checkpointing is on; the SDK store mirror excludes them too [documented session-storage]), `/private/tmp/claude-<uid>/…/tasks/*.output`, and MCP logs. Running background Bash and subagents are not restored, only noted in the transcript [documented sessions].
- **Model and provider:** resume continues on the session's model unless `--model` is given [documented sessions]. Thinking signatures are opaque API tokens. Whether the real API accepts them under another account or org is [not verified]; the mock does not check them.
- The transcript holds no machine id or hash beyond `cwd` and `gitBranch` [verified line keys].

**Export and delete.** `/export` (interactive), control `export_conversation` [source], the SDK's `SessionStore` mirror (`append`/`load`, subpath `subagents/agent-<id>`) [documented session-storage], `claude project purge [path] [--dry-run] [-y]` [help], `--no-session-persistence` [help]. Transcripts are swept after 30 days (`cleanupPeriodDays`) [documented sessions], so the platform's copy must be the authoritative one.

### 3.3 Subagents

- **Sources and priority** [documented sub-agents]: managed > `--agents` JSON (session) > project `.claude/agents/*.md` (scanned from cwd up to the repo root) > user `~/.claude/agents/` (presumably `$CLAUDE_CONFIG_DIR/agents` [inferred]) > plugin. Inline example: `--agents '{"probe-helper":{"description":"…","prompt":"…","model":"sonnet","tools":["mcp__probe__ping"],"effort":"low"}}'`; with `-p` a file path also works. Both `probe-helper` (inline) and `file-helper` (from `projF/.claude/agents/file-helper.md`) appeared in `init.agents` [verified e1].
- **Fields** (frontmatter or JSON; the JSON form uses `prompt` for the body) [documented]: `name`, `description` (required), `tools`, `disallowedTools`, `model` (`sonnet`, `opus`, `haiku`, `fable`, a full id, or `inherit`), `permissionMode`, `maxTurns`, `autoCompactWindow` (≥2.1.296), `skills`, `mcpServers`, `hooks`, `memory`, `background`, `omitClaudeMd`, `effort`, `isolation: worktree`, `color`, `initialPrompt`.
- **Related switches** [documented]: `CLAUDE_AGENT_SDK_DISABLE_BUILTIN_AGENTS=1` removes the built-ins (`-p` and SDK). `--append-subagent-system-prompt[-file]` appends text to every subagent's system prompt.
- **On the wire** [verified e1, mock request log]: the lead sent `claude-haiku-4-5-20251001` with `thinking:{type:"enabled",budget_tokens:31999}` and the full tool list. The subagent sent `claude-sonnet-5-5` with `thinking:{type:"adaptive"}`, `output_config:{effort:"low"}`, `tools:["mcp__probe__ping"]`.
- **Invocation.** The lead calls the `Agent` tool: `{"name":"Agent","input":{"subagent_type":"probe-helper","description":"probe task","prompt":"Say hi"}}` [verified e1].
  - Custom subagents start **in the background** by default (`task_started.is_backgrounded:true`). The tool result is plain text: `Async agent launched successfully … agentId: abda70f79f215a870 … output_file: /private/tmp/claude-<uid>/…/tasks/<id>.output`.
  - Follow-ups use `SendMessage` to the agentId [documented].
  - Parallel: two `Agent` blocks in one message ran as two concurrent tasks, `subagent_stats.spawned:2` [verified par].
  - Nesting: up to 3 layers by default [documented].
- **Parent stream** [verified e1]:
  - `{"type":"system","subtype":"task_started","task_id":"abda70f79f215a870","tool_use_id":"toolu_…","description":"probe task","subagent_type":"probe-helper","is_backgrounded":true,"spawn_depth":1,"task_type":"local_agent","prompt":"Say hi"}`
  - `{"type":"system","subtype":"task_progress","task_id":"…","usage":{"total_tokens":136,"tool_uses":1,"duration_ms":20},"last_tool_name":"mcp__probe__ping"}`
  - The subagent's `assistant` lines (thinking, tool_use, text) and `user` lines (tool_result), each with `parent_tool_use_id` = the `Agent` tool_use id. These arrived **without** `--forward-subagent-text`. Help says that flag forwards subagent text and thinking, so set it anyway [inferred].
  - `{"type":"system","subtype":"task_updated","task_id":"…","patch":{"status":"completed","end_time":…}}`
  - `{"type":"system","subtype":"task_notification","task_id":"…","status":"completed","output_file":"…","summary":"helper-ok","usage":{…}}`
  - `background_tasks_changed {tasks:[…]}`
  - `result.subagent_stats` = `{spawned, requested{background,foreground,unset}, started_in_background, max_depth, completed, failed, killed{…}, refused{depth_limit,concurrency_limit,budget}, by_type{"probe-helper":1}}`
  - The lead receives the subagent's report in a **new turn** (a second `system/init` + `result`) in the same process.
- **Transcripts** [verified]: `projects/<proj>/<sid>/subagents/agent-<agentId>.jsonl`. Every line has `isSidechain:true, agentId`. The file holds the initial user prompt, the `environment`, `model`, `instructions` and `prompt_snapshot` attachments, `thinking`, `tool_use`, `tool_result` (with `toolUseResult`) and the final text. That is complete enough for RUN-10.
- **Meta file and ids** [verified]: `agent-<agentId>.meta.json` = `{"agentType":"probe-helper","description":"probe task","toolUseId":"toolu_…","spawnDepth":1,"requestShape":"background","requestNonInteractive":true}`. Mapping: `task_id` = `agentId` = the file suffix, and `toolUseId` links back to the lead's `Agent` call.

### 3.4 Tool injection (MCP) and tool limits

- `--mcp-config` takes files or inline JSON strings, and `--strict-mcp-config` ignores user, project and `.mcp.json` servers [help]. Nothing global is written: the owner's `~/.claude.json` sha256 was unchanged after all probes [verified].
  - **stdio:** `{"mcpServers":{"probe":{"type":"stdio","command":"python3","args":["-I","…/probe_mcp.py"],"env":{"K":"v"}}}}` gave `init.mcp_servers:[{"name":"probe","status":"connected","source":"dynamic"}]` and the tool `mcp__probe__ping` [verified d2]. That `env` reaches the child is [documented mcp], not checked.
  - **HTTP:** `{"mcpServers":{"probe":{"type":"http","url":"http://127.0.0.1:18766/mcp","headers":{"X-Probe-Header":"…"}}}}`. The header arrived on `server/discover`, `initialize`, `notifications/initialized`, `tools/list` and `tools/call` [verified d3, `scratch/mcp/http-requests.jsonl`]. A per-session bearer goes in `headers.Authorization`. Environment-variable expansion inside config values is [documented mcp], not verified.
  - Runtime changes: control `mcp_set_servers` / `mcp_status` [source, not verified]. Per subagent: the `mcpServers` field [documented].
- **MCP calls need permission.** With no allow rule and no prompt handler they are denied (§3.6). Allow with `--allowedTools mcp__probe__ping`, or server-wide with `mcp__probe` [verified d2, d3].
- **Per-session permissions:** `--allowedTools` / `--disallowedTools` with rule syntax such as `Bash(git *)`, or `--settings '{"permissions":{"allow":[…],"ask":[…],"deny":[…]}}'` (lists merge with other settings sources) [documented cli-reference, permissions]. Per subagent: `tools`, `disallowedTools`, `permissionMode` [documented; the `tools` restriction verified e1].
- **Built-in tools:** `--tools ""` (none) or `--tools "Read,Edit"`, `--disallowedTools`, and `--restricted` (drops Bash, code-running tools and WebFetch, ignores user/project/local settings, confines file tools) [help]. Not exercised.
- **Isolation gotchas:**
  - [verified] Ancestor directories of the workspace are scanned. A rules file under `~/.claude/rules/` loaded as a **Project** instruction because the scratch cwd is under `$HOME`, even with `CLAUDE_CONFIG_DIR` elsewhere.
  - [documented headless] Without `--setting-sources` or `--bare`, a `-p` run applies the project's `.claude/settings.json` hooks and connects `.mcp.json` servers with no trust prompt.
  - [help] `--bare` skips all discovery but refuses OAuth and the Keychain (API key only), so subscription members can't use it.

### 3.5 Accounts, usage, limits, terms

- **Login.** `claude auth login [--claudeai|--console] [--email] [--sso]` [help]. The flow opens a browser: "If your browser shows a login code instead of redirecting back after you sign in, paste it into the terminal at the `Paste code here if prompted` prompt" [documented authentication]. So it can be finished over a remote terminal with a browser on another device [inferred; not run because the rules forbid it]. `claude setup-token` runs the same flow and **prints** a one-year token, without saving it, for `CLAUDE_CODE_OAUTH_TOKEN` [documented]. That token can't open Remote Control sessions or fetch claude.ai connectors, and `--bare` ignores it [documented].
- **Credential storage** (never read):
  - macOS Keychain generic password, service `Claude Code-credentials` for the default root. Docs: Claude Code "keys the macOS Keychain entry to that directory too, so a session with a different `CLAUDE_CONFIG_DIR` reads a different entry" [documented authentication]. This Mac has items `Claude Code-credentials` and `Claude Code-credentials-<suffix>` [verified with `security dump-keychain`, service names only].
  - Fallback file `<root>/.credentials.json`, mode 0600, used when the Keychain refuses writes (e.g. locked over SSH). This is the default on Linux; Windows uses `%USERPROFILE%\.claude\.credentials.json` [documented]. `~/.claude/.credentials.json` does not exist here [verified].
- **Several accounts per machine.** Use one `CLAUDE_CONFIG_DIR` per member. "Each directory has its own settings, session history, and claude.ai login or API key" [documented authentication#log-in-with-multiple-accounts]. Verified: everything the CLI wrote during probes landed in the scratch root, except the out-of-root stores in §3.2. Caveat: "Separate directories don't keep two Claude Console sign-ins without an API key apart" [documented].
- **Auth precedence** [documented]: cloud provider env > `ANTHROPIC_AUTH_TOKEN` > `ANTHROPIC_API_KEY` > `apiKeyHelper` > `CLAUDE_CODE_OAUTH_TOKEN` > ant profiles > `/login` OAuth. So the worker must **strip** `ANTHROPIC_*` from the child's environment when a member uses a subscription.
- **Identity without touching the token:**
  - `claude auth status --json` exits 0 when logged in and 1 when not. Keys here: `loggedIn, authMethod, apiProvider, analyticsDisabled, projectsDirectory, configDirectory` [verified, logged out]. For `authMethod:"claude.ai"` it adds `email, orgId, orgName, subscriptionType` [source]. `authMethod` ∈ `none, claude.ai, oauth_token, api_key, api_key_helper, third_party` [documented cli-reference].
  - `--text` shows `Login: Expired — log in again` for a dead login [verified]. `loginExpiresAt` needs ≥2.1.318 [documented].
  - Non-secret account metadata lives in `<root>/.claude.json` → `oauthAccount`, with keys `accountUuid, emailAddress, organizationUuid, organizationName, organizationType, billingType, seatTier, userRateLimitTier, organizationRateLimitTier, hasExtraUsageEnabled, subscriptionCreatedAt, …` [verified key names only].
  - In the protocol, the `initialize` response has `account{tokenSource, apiKeySource, apiProvider}` [verified].
- **Usage and limits:**
  - Per turn: `result.usage` and `result.modelUsage` [verified].
  - Control `get_usage` (no turn) under API-key auth returned `{"session":{"total_cost_usd":…,"total_api_duration_ms":…,"total_duration_ms":…,"total_lines_added":0,"total_lines_removed":0,"model_usage":{…}},"subscription_type":null,"rate_limits_available":false,"rate_limits":null,"behaviors":null}` [verified]. With a subscription, `rate_limits` should be populated [inferred].
  - `{"type":"rate_limit_event","rate_limit_info":{"status":"allowed"|"allowed_warning"|"rejected","resetsAt":<epoch s>,"utilization":…,"errorCode":"credits_required",…}}` [documented agent-sdk/typescript#sdkratelimitevent]. The bundle builds it from `anthropic-ratelimit-unified-*` response headers (`status`, `reset`, `representative-claim`, `overage-status`, …) and adds `rateLimitType` / `overageStatus` [source]. The mock sent those headers on both a 200 and a 429, and **no** `rate_limit_event` appeared under API-key auth. So it is subscription-only [absence verified; cause inferred].
  - 429 handling: see §3.1 [verified rl]. The internal error object carries `rateLimits{rateLimitType, resetsAt}` from the unified headers [source]. Whether that reaches the stream is [not verified].
  - `/usage` shows plan usage bars for Pro, Max and Ultra [documented costs]. Control `get_status` returns a `sections[]` table (version, session id, cwd, API key source, base URL, model, …) [verified].
- **Terms** (read 2026-11-30):
  - https://code.claude.com/docs/en/legal-and-compliance: "**OAuth authentication** is intended exclusively for purchasers of Claude Free, Pro, Max, Ultra, Team, and Enterprise subscription plans and is designed to support ordinary use of Claude Code and other native Anthropic applications."
  - Same page: "Anthropic does not permit third-party developers to offer Claude.ai login into their own applications, or to route requests through Free, Pro, Max, or Ultra plan credentials on behalf of their users. Moreover, developers may not collect, store, or intermediate Claude.ai credentials or session tokens — sign-in to a Claude account must complete through Anthropic's own flow."
  - Same page: "Nor does it prevent an end user from signing in to the unmodified Claude Code binary with their own Claude subscription, including where a platform hosts Claude Code as described under *Can customers offer Claude Code in their products?* above."
  - Same page, on offering Claude Code in products: "**The Claude Code binary must not be modified.** … customers may not remove, disable, or restrict any authentication method built into it" and "Each end user must authenticate with their own Anthropic API key, Claude subscription plan credentials, or 3P inference provider credential".
  - Same page: "Advertised usage limits for Pro, Max, and Ultra plans assume ordinary, individual usage of Claude Code and the Agent SDK."
  - https://www.anthropic.com/legal/consumer-terms (Effective Oct 8, 2025), prohibited uses: "Except when you are accessing our Services via an Anthropic API Key or where we otherwise explicitly permit it, to access the Services through automated or non-human means, whether through a bot, script, or otherwise."
  - **Reading** [inferred, not legal advice]: Gremlet's model matches the explicitly allowed case: each member signs in **themselves**, with `claude auth login` on the worker, into the **unmodified** binary. Gremlet must never receive, store, sync or proxy a member's OAuth credentials or `setup-token` token; that would be "collect, store, or intermediate". Unattended agent teams on a consumer plan sit in tension with "ordinary, individual usage" and with the consumer-terms automation clause, even though Anthropic itself documents `-p`, the SDK and `setup-token` with subscriptions. That is a policy call for the owner. API keys are the unambiguous path.

### 3.6 Permission prompts

- **Modes:** `default` (= `manual`), `acceptEdits`, `auto` (classifier), `dontAsk` (denies anything that would prompt), `plan`, `bypassPermissions` (needs `--allow-dangerously-skip-permissions` or `--dangerously-skip-permissions`) [help, documented sub-agents]. Change at runtime with control `set_permission_mode` [documented].
- **Drift** [verified a vs b, c1, c2, c3]: with no `--permission-mode`, `init.permissionMode` was `default` on the first run in a fresh config root and `auto` on every later run, and an `auto_mode` attachment was written into the transcript. Always pass the mode explicitly.
- **No handler** (plain `-p`, or `--permission-prompts none`): calls that would prompt are auto-denied and the model continues [verified d1]. The stream shows:
  - `{"type":"system","subtype":"permission_denied","tool_name":"mcp__probe__ping","tool_use_id":"toolu_…","message":"Claude requested permissions to use mcp__probe__ping, but you haven't granted it yet."}`
  - a `tool_result` with `is_error:true` and `tool_result_meta:[{"non_execution_kind":"user-rejected"}]`
  - `result.permission_denials:[{tool_name,tool_use_id,tool_input}]`
- **Host handler** (`--permission-prompt-tool stdio`, which is what the SDK's `canUseTool` uses) [verified perm]:
  - Request: `{"type":"control_request","request_id":"1a5f…","request":{"subtype":"can_use_tool","tool_name":"Bash","display_name":"Bash","input":{"command":"echo probe-bash > bash-out.txt","description":"probe"},"description":"probe","permission_suggestions":[{"type":"addRules","rules":[{"toolName":"Bash","ruleContent":"echo probe-bash *"}],"behavior":"allow","destination":"localSettings"},{"type":"addDirectories","directories":["…/projG"],"destination":"session"}],"blocked_path":"…/projG/bash-out.txt","tool_use_id":"toolu_…"}}`. MCP calls add `mcp_server:{name,source}`.
  - Allow: `{"type":"control_response","response":{"subtype":"success","request_id":"1a5f…","response":{"behavior":"allow","updatedInput":{…}}}}`. The tool ran.
  - Deny: the same envelope with `"response":{"behavior":"deny","message":"Denied by Gremlet probe","interrupt":false}`. The tool_result is an error with that message and `non_execution_kind:"permission-rule"`, plus an entry in `permission_denials`.
  - `updatedPermissions` (built from `permission_suggestions`) can persist rules [documented user-input].
  - Read-only shell commands (`sleep 20; echo slept`) ran in `default` mode without asking [verified f].
- **Nobody answers a `can_use_tool`** [verified noanswer]: the turn blocks; no timeout fired in 20 s. When stdin closed, the tool failed with `Tool permission request failed: AbortError: Tool permission stream closed before response received` and the turn ended as a denial. Gremlet needs its own timeout that answers `deny`.
- **Other routes:** `--permission-prompt-tool mcp__<server>__<tool>` (an MCP tool that returns allow or deny) [documented cli-reference]; a `PermissionRequest` hook [documented hooks]; a per-tool `always_ask` policy [documented]. Permission prompts from background subagents surface in the main session and name the subagent [documented sub-agents]. Sandbox settings exist (`get_sandbox_dialog` [source]) but were not researched.

## 4. Adapter notes for Gremlet

**Process model.** Run one long-lived `claude -p --input-format stream-json --output-format stream-json --verbose --include-partial-messages` child per active team session, and speak the control protocol directly from Rust; no Node SDK is needed. Send `control_request initialize` first and keep its `models`, `agents`, `account` and `capabilities`. MCP config, agents and tool flags are launch-only [documented], so restart the child when they change.

| Operation | Implementation |
|---|---|
| start | Generate a UUID and pass `--session-id`. Env: `CLAUDE_CONFIG_DIR=<member root>`, `CLAUDE_CODE_PROJECT_DIR_NAME=<session key>`. Strip `ANTHROPIC_*` unless the member chose an API key. Pass `--permission-mode`, `--model` and `--effort` explicitly |
| resume | Same env; `--resume <uuid> --system-prompt-snapshot off` (or start every session with `--exclude-dynamic-system-prompt-sections`); repeat all launch-only flags |
| deliver message | stdin `{"type":"user","message":{"role":"user","content":…},"parent_tool_use_id":null}` |
| steer | Same line with `"priority":"now","origin":{"kind":"human"}`. Lands at the next model call after the running tool finishes |
| queue | `"priority":"later"` |
| interrupt | `control_request {subtype:"interrupt"}` (optionally `cancel_queued:true`); expect `terminal_reason` `aborted_streaming` or `aborted_tools` |
| stream events | `stream_event` deltas → live text and reasoning; `assistant` blocks → final text, thinking, tool_use; `user` tool_result + `tool_use_result` → results; `system/task_*` → subagent lifecycle; attribute subagent output by `parent_tool_use_id` |
| usage and cost | `result.usage` per turn. `result.modelUsage` and `total_cost_usd` are cumulative per process, so take differences. `get_usage` on demand |
| end reason | Read `result.subtype`, `is_error`, `terminal_reason`, `stop_reason` and `api_error_status` together: `subtype:"success"` can still have `is_error:true` |
| session export | Tar `$C/projects/<key>/` (`<sid>.jsonl`, `<sid>/subagents/*`, `memory/`); tail the JSONL while running for continuous sync |
| session import | Untar into `$C/projects/<key>/` on the new worker (any dir name works), then resume as above |
| roster sync | Generate the `--agents` JSON at every launch (`description`, `prompt`, `model`, `effort`, `tools`, `disallowedTools`, `mcpServers`, `permissionMode`); optionally `CLAUDE_AGENT_SDK_DISABLE_BUILTIN_AGENTS=1`. Attribute work by `task_started.subagent_type` + `task_id` |
| MCP injection | `--mcp-config '<json>' --strict-mcp-config` with a `type:"http"` Gremlet server and a per-session bearer in `headers`; allow its tools with `--allowedTools mcp__gremlet` |
| permission bridge | `--permission-prompt-tool stdio`; forward `can_use_tool` to the platform; answer `allow` or `deny`; deny on timeout |
| account selection | One `CLAUDE_CONFIG_DIR` per member per worker. The member runs `CLAUDE_CONFIG_DIR=… claude auth login` in a worker terminal. Detect state with `claude auth status --json` |
| limit detection | `rate_limit_event` (subscription), `system/api_retry`, assistant `error`, `get_usage().rate_limits` |

**PRD requirements it cannot fully meet, and the nearest it can do:**
- **AGT-8 / WRK-12, exact portability.** History keeps old absolute paths, and side stores (`/tmp` task outputs, MCP logs, file-history checkpoints) do not travel. Nearest: sync only `projects/<key>/`, use a fixed `CLAUDE_CODE_PROJECT_DIR_NAME`, and resume with `--system-prompt-snapshot off`; the model is told the new cwd. Keeping the same workspace path layout on every worker reduces path drift.
- **RUN-5, steering inside a streaming model call.** Not possible. Delivery waits for the next model call, after the running tool completes, and `now` did not move the Bash to the background here. Nearest: `priority:"now"`, or interrupt and resend.
- **AGT-17 / WRK-5, several accounts without a local login per member.** Each member must sign in on each worker under their own config root, and the terms forbid Gremlet from shipping their tokens around. Nearest: a per-member `CLAUDE_CONFIG_DIR`, with re-login prompts raised from `auth status`.
- **AGT-10, limit state with API keys.** API keys have no plan windows, only 429s and retry events. The subscription path (`rate_limit_event`, `get_usage`) was not verified hands-on.
- **AGT-18, synchronous subagents.** Custom subagents start in the background and report in a later turn. Nearest: treat the lead's run as finished only when `background_tasks_changed` shows no tasks and the final `result` has arrived.

## 5. What I could not verify, and why

- **Anything that needs a real login.** The CLI is logged out (dead refresh token) and the rules forbid signing in. Unverified as a result: the real model's thinking format, acceptance of signatures after a move, `rate_limit_event` and `get_usage().rate_limits` under a subscription, `auth status` fields when logged in, the login flow over a remote terminal, and `setup-token`.
- **The Keychain suffix algorithm** (`<suffix>` per config root): not found in the bundle quickly, and the item itself was not opened.
- **Not exercised:** `--setting-sources`, `--tools`, `--restricted`, session-level `--effort`, `--fork-session`, nested subagents, file-history checkpoints and `rewind_files`, `mcp_set_servers`, sandbox, hooks, and agent teams (https://code.claude.com/docs/en/agent-teams, not evaluated).
- **MCP config details:** whether stdio `env` reaches the child, and environment-variable expansion in MCP config values.

## 6. Probe log

**Paid turns: 0** (budget of 8 unused). Every run below hit the local mock `scratch/mock/mock_anthropic.py`, which logged requests to `scratch/mock/requests.jsonl` with `x-api-key` and `authorization` redacted. Common settings: `ANTHROPIC_API_KEY=dummy-not-a-real-key`, `CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1`, `DISABLE_AUTOUPDATER=1`, `CLAUDE_CONFIG_DIR` under scratch, cwd under scratch, and `--model haiku` except where the default was the point. About 25 CLI starts in total.

| Probe | Stream file(s) in scratch | Purpose |
|---|---|---|
| a | a-stream.jsonl | headless start, partial messages |
| b | b-stream.jsonl | resume in the same cwd |
| c1 | c1-stream.jsonl | resume from another cwd, same root |
| c2, c2b | c2-stream.jsonl, c2b-stream.jsonl | resume under a new root + HOME + cwd; unknown id |
| c3 | c3a/c3b/c3c/c3d-stream.jsonl | `CLAUDE_CODE_PROJECT_DIR_NAME` move; snapshot on and off |
| x | x-stream.jsonl | `--exclude-dynamic-system-prompt-sections` |
| d1, d2, d3 | d1/d2/d3-stream.jsonl | MCP stdio denied, then allowed; MCP HTTP with header |
| e1, par | e1-stream.jsonl, par-stream.jsonl | inline + file subagents; parallel subagents |
| f | f-stream.jsonl | long-lived: queue, interrupt, steer `now`, `later`, control queries |
| perm, noanswer | perm-stream.jsonl, noans-stream.jsonl | `can_use_tool` allow and deny; unanswered prompt |
| kill | kill-stream.jsonl, kill-resume.jsonl | SIGKILL mid-turn, then resume |
| rl | rl-stream.jsonl | 429 retry and error shape |

**Owner state.** `~/.claude.json` sha256 identical before and after (`shasum -a 256 -c owner-claude-json.sha` OK). `find ~/.claude -newer marker-before` returned nothing. The Keychain was never read or written; only item service names were listed.

**Files created outside scratch, all removed** (lists in `scratch/cleanup-list.txt` and `scratch/cleanup-list-2.txt`):
- `/private/tmp/claude-<uid>/fswatch-probe-*`: 17 dirs, one per CLI start, with birth times inside my run window
- `/private/tmp/claude-<uid>/-Users-<user>--capy-work-gremlet-research-claude-code-scratch-projF` and `…-projG` (background task outputs)
- `~/Library/Caches/claude-cli-nodejs/-Users-<user>--capy-work-gremlet-research-claude-code-scratch-projE`, `…-projF`, `…-projG` (MCP logs)
- `/tmp/cc-socks/<pid>.sock` (left by the SIGKILLed probe; the other per-run sockets removed themselves)

**Left untouched:** `~/.local/state/claude/locks/` (its mtime changed, but nothing of mine remains in it), the pre-existing `/tmp/cc-socks/<pid>.sock`, and `/private/tmp/claude-<uid>/<another project's directory>`; all three are the owner's. The mock and MCP probe servers are stopped. Scratch still holds the probe config roots `cfgA`–`cfgE`, which contain mock transcripts only and no credentials.
