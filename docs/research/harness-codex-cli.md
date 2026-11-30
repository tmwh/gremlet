# Harness research: Codex CLI (OpenAI) for Gremlet

> One of three evidence reports behind [harness-capabilities.md](harness-capabilities.md), written on 2026-11-30. Paths under `~/.capy/work/gremlet-research/` name the research scratch directory with the probe scripts and raw event streams; it is not part of the repository. Account identifiers, plan names, and machine-specific names have been removed.

Labels: **[verified]** ran here (command given), **[documented]** (URL), **[source]** (repo path at tag `rust-v0.172.0`, commit `3d86e43b075adeba2193ec5c22ac92f55afd82e6`), **[inferred]**, **[not verified]** (reason given). Scratch dir for every probe: `~/.capy/work/gremlet-research/codex-cli-scratch` (abbreviated `$S`). `~` = `~`. All docs read 2026-11-30.

## 1. Versions and sources

- Installed: `codex-cli 0.172.0`, `~/.local/bin/codex` → `~/.codex/packages/standalone/releases/0.172.0-aarch64-apple-darwin/bin/codex` (Mach-O arm64) **[verified]** `codex --version`, `ls -la`.
- Source: `github.com/openai/codex` tag `rust-v0.172.0` (commit `3d86e43b`, 2026-11-23), cloned to `$S/src` **[verified]** `git ls-remote`, `git clone --depth 1 --branch rust-v0.172.0`.
- Protocol schema generated from the installed binary: `$S/schema`, `$S/schema-exp` (`--experimental`), `$S/ts` **[verified]** `codex app-server generate-json-schema --out schema [--experimental]`, `codex app-server generate-ts --out ts`.
- `--help` for every subcommand captured in `$S/help/*.txt` **[verified]**.
- Docs, fetched as Markdown with `curl https://developers.openai.com/codex/<page>.md` (copies in `$S/docs/`; the pages link onward to `learn.chatgpt.com/docs/...` with the same content):
  - https://developers.openai.com/codex/app-server
  - https://developers.openai.com/codex/noninteractive
  - https://developers.openai.com/codex/subagents
  - https://developers.openai.com/codex/auth and https://developers.openai.com/codex/auth/ci-cd-auth
  - https://developers.openai.com/codex/enterprise/access-tokens
  - https://developers.openai.com/codex/config-reference, /config-advanced, /mcp, /hooks, /rules, /guides/agents-md, /agent-approvals-security, /concepts/sandboxing, /sdk, /cli/reference, /pricing
  - https://openai.com/policies/terms-of-use/ and https://openai.com/policies/service-terms/

## 2. Capability matrix

| Capability | Supported? | How | Evidence | Caveats |
|---|---|---|---|---|
| Headless start | yes | `codex app-server` (stdio JSON-RPC): `initialize`, `thread/start`, `turn/start`; or `codex exec --json "<prompt>"` | [verified] probes 1, 4-8; `$S/out/*.jsonl` | `exec` needs `--skip-git-repo-check` outside git and `</dev/null` (it reads piped stdin) |
| Structured event stream | yes | app-server notifications (`turn/*`, `item/*`, `thread/*`); `exec --json` JSONL (`thread.started`, `turn.*`, `item.*`, `error`) | [verified] | `exec --json` is a reduced projection without deltas |
| Text deltas | yes (app-server) | `item/agentMessage/delta {threadId, turnId, itemId, delta}` | [verified] `$S/out/d_mcp.jsonl` | none in `exec --json` [source] `exec/src/exec_events.rs` |
| Reasoning events | partial | `reasoning` item `{summary, content}`; `item/reasoning/summaryTextDelta`, `summaryPartAdded`, `textDelta` | [documented] app-server#items; [not verified] (effort `low`, summary `none` produced none) | raw reasoning persisted only as `encrypted_content`; readable text = summaries when `model_reasoning_summary` is not `none` |
| Tool call + result events | yes | items `commandExecution`, `fileChange`, `mcpToolCall` (arguments + result), `dynamicToolCall`, `webSearch`, `collabAgentToolCall`; `item/started` then `item/completed` | [verified] samples in 3.1 | an interrupted turn leaves the running tool item without `item/completed` [verified] |
| Resume by id | yes | `thread/resume {threadId}`; `codex exec resume <id> "<prompt>"` | [verified] turns 2, 3 | |
| Long-lived process across turns | yes | one `codex app-server` process, many threads and turns | [verified] turns 6-7 in one process | `exec` is one process per turn |
| Interrupt | yes | `turn/interrupt {threadId, turnId}` → `turn/completed` with `status:"interrupted"` | [verified] turn 8 (10 ms) | |
| Steer mid-turn | yes | `turn/steer {threadId, expectedTurnId, input}` | [verified] turn 6 | `-32600` if no active turn or wrong id |
| Queue after turn | yes (experimental API) | `thread/queue/add {threadId, clientUserMessageId, input}`, auto-dispatched when the thread goes idle; CLI `codex queue --thread --message` | [verified] turn 7 | needs `capabilities.experimentalApi=true`; durable in `queue_1.sqlite` |
| Stop reason | partial | `turn/completed.turn.status` ∈ `completed` / `interrupted` / `failed`, plus `error.codexErrorInfo` | [verified] all three seen | no finer reason (max tokens etc.) |
| Usage per turn | yes | `thread/tokenUsage/updated {tokenUsage:{total, last, modelContextWindow}}` after every model request | [verified] | `exec --json` `turn.completed.usage` is the thread's cumulative total [verified]; [source] `exec/src/event_processor_with_jsonl_output.rs:538` |
| Cost | no | tokens only; plan usage as `usedPercent` | [verified] | compute USD client-side for API-key use |
| Session file location | yes | `$CODEX_HOME/sessions/YYYY/MM/DD/rollout-<local time>-<threadId>.jsonl` plus `state_5.sqlite`, `thread_history_1.sqlite` | [verified] | |
| Session relocation via env/flag | yes | `CODEX_HOME=<existing dir>`; `CODEX_SQLITE_HOME` / `sqlite_home`; `log_dir` | [verified] `initialize.result.codexHome`; [source] `core/src/config/mod.rs:295` | relocates auth too |
| Resume under another cwd | yes | `thread/resume {cwd}`; `codex exec -C <new> resume <id>` | [verified] turn 3 (`pwd` = new path, history intact) | `-C` must precede `resume` |
| Resume on another machine | yes (file copy) | copy the rollout file into `$CODEX_HOME/sessions/YYYY/MM/DD/` keeping its name, then resume by id | [verified] fresh `CODEX_HOME`, and owner home after deleting DB rows | unstable `thread/resume.path` failed; old absolute paths stay in history |
| Subagent definition per project | yes | `.codex/agents/*.toml` or `[agents.<name>]` in `.codex/config.toml` | [documented] subagents; [source] `agent-roles/src/loader.rs:78` | project layers load only for trusted projects |
| Subagent definition per session (inline) | yes | `thread/start.config = {agents:{<name>:{description, config_file}}}` or `-c agents.<name>.config_file=...` | [verified] turn 5 | `config_file` = absolute path to a role TOML; no inline instructions key |
| Per-subagent model | yes | role TOML `model`, `model_reasoning_effort`; or `spawn_agent` arguments | [verified] `subAgentActivity.model/reasoningEffort` | |
| Per-subagent tool limits | partial | role TOML `[features] shell_tool/apps/plugins/memories/request_permissions_tool = false`, `skills.config` | [documented] subagents | sandbox, approvals, `mcp_servers` cannot differ per subagent |
| Subagent events in parent stream | yes | child `turn/*`, `item/*`, `thread/tokenUsage/updated` arrive on the same connection with the child `threadId`; lead gets `subAgentActivity` and `collabAgentToolCall` items | [verified] `$S/out/e_subagent.jsonl` | `spawn_agent` call itself is not an item |
| Subagent transcript stored | yes | separate rollout file per child; `thread_spawn_edges` row; child `session_meta.source.subagent.thread_spawn` | [verified] | lead→child task text stored as `encrypted_content` |
| Parallel subagents | yes | `agents.max_concurrent_threads_per_session` | [documented] subagents | not exercised |
| Nested subagents | partial | v2 agent paths (`/root/echoer`) with `depth`; `agents.max_depth` "Ignored by V2" | [source] `config/src/config_toml.rs:816` | [not verified] |
| MCP per session (stdio) | yes | `thread/start.config.mcp_servers.<id> = {command, args, env, cwd, required}`; or `-c mcp_servers.<id>.command=...` | [verified] turn 4 | user-level MCP servers and plugins still load |
| MCP per session (HTTP + headers) | yes | `mcp_servers.<id>.url`, `http_headers`, `env_http_headers`, `bearer_token_env_var`, `http_headers_helper` | [documented] config-reference | [not verified] |
| Built-in tool disable | partial | `features.shell_tool=false`, `web_search="disabled"`, `features.apps/plugins=false`, `agents.enabled=false`, MCP `enabled_tools` / `disabled_tools` | [documented] config-reference | no single allowlist of built-ins |
| Permission modes | yes | `approvalPolicy` `on-request` / `never` / `{granular}`; `sandbox` `read-only` / `workspace-write` / `danger-full-access`; permission profiles | [verified] used; [documented] | `untrusted` retired |
| Programmatic permission answers | yes | server→client requests `item/commandExecution/requestApproval`, `item/fileChange/requestApproval`, `item/permissions/requestApproval`, `mcpServer/elicitation/request`, `item/tool/requestUserInput` | [documented]; schema [verified] | round trip [not verified] (no prompt arose) |
| System prompt append per session | yes | `thread/start.developerInstructions` (or `-c developer_instructions=`); `baseInstructions` replaces the base prompt | [verified] turn 4 (`[GREMLET-DEV]` suffix obeyed) | |
| Instruction files | yes | `AGENTS.override.md` / `AGENTS.md` (global in `$CODEX_HOME`, then project root → cwd), `project_doc_fallback_filenames`, 32 KiB cap | [documented] guides/agents-md | `thread/start` returns `instructionSources` |
| Model selection | yes | `thread/start.model`, `turn/start.model`, `-m`; list via `model/list` | [verified] | |
| Reasoning effort | yes | `turn/start.effort`; `-c model_reasoning_effort=` | [verified] `low` | allowed values per model in `model/list` |
| Subscription login headless | yes | `codex login --device-auth`; app-server `account/login/start {type:"chatgptDeviceCode"}` → `verificationUrl`, `userCode` | [documented] auth, app-server | not run (rule) |
| Credential location | yes | default `cli_auth_credentials_store="file"` → `$CODEX_HOME/auth.json` (0600); keyring: service `Codex Auth`, account `cli|<sha256(canonical CODEX_HOME)[0:16]>` | [verified] file + key names; [source] `login/src/auth/storage.rs:307-320`, `config/src/types.rs:137` | |
| Multiple accounts via config root | yes | one `CODEX_HOME` per member | [verified] fresh home → `account:null` | sessions and DBs are per home too |
| API key fallback | yes | `account/login/start {type:"apiKey"}`; `codex login --with-api-key` (stdin); `CODEX_API_KEY` for `exec` / `review` | [documented]; [source] | standalone `app-server` ignores `CODEX_API_KEY` [source] `app-server/src/config_manager.rs:438` |
| Signed-in identity query | yes | `account/read {refreshToken:false}` → `type`, `email`, `planType`; `codex login status` | [verified] | |
| Rate-limit / window reporting | yes | `account/rateLimits/read`, `account/rateLimits/updated`, rollout `token_count.rate_limits` | [verified] | |
| Terms allow automated use of subscription | unclear, leaning no for hosted use | docs steer automation to API keys; "App-server authentication has never been permitted for commercial or hosted services" | [documented] quotes in 3.5 | needs a legal call |

## 3. Findings

### 3.1 Programmatic control

Supported ways to drive Codex without the TUI:

1. `codex app-server`: JSON-RPC 2.0 without the `"jsonrpc"` field, newline-delimited on stdio (default), or WebSocket on `ws://IP:PORT` / `unix://[PATH]` (WebSocket is "experimental and unsupported") [documented] app-server#protocol. The VS Code extension, the Python SDK and `codex exec` itself use it; `exec` runs an in-process app-server client [source] `exec/src/lib.rs:25` (`InProcessAppServerClient`).
2. `codex exec --json`: one process per turn, JSONL on stdout [verified]; `codex exec resume <id>` / `--last`; `codex exec fork` [verified help].
3. TypeScript SDK: spawns `codex exec --experimental-json` per turn [source] `sdk/typescript/src/exec.ts:95`. Python SDK drives app-server [documented] sdk.
4. `codex mcp-server`: removed. "The `codex mcp-server` command and standalone `codex-mcp-server` binary have been removed. Use the Codex app server" [documented] sdk; `codex mcp-server --help` now prints the root help [verified].
5. `codex app-server daemon`, `--remote ws://…`, `remote-control`: shared background-server modes [verified help]; Gremlet does not need them.

**Recommended: `codex app-server` over stdio, one long-lived process per (worker, member home).**

Handshake [verified] (client: `$S/tools/asclient.py`):
```json
{"method":"initialize","id":1,"params":{"clientInfo":{"name":"gremlet_probe","title":"…","version":"0.0.1"},"capabilities":{"experimentalApi":true}}}
{"id":1,"result":{"userAgent":"gremlet_probe/0.172.0 (Mac OS 15.6.1; arm64) …","codexHome":"~/.codex","platformFamily":"unix","platformOs":"macos"}}
{"method":"initialized"}
```
`experimentalApi:true` is required for `thread/queue/*` and other gated fields; without it they fail with "`<descriptor> requires experimentalApi capability`" [documented]. `clientInfo.name` is reported to OpenAI's Compliance Logs Platform, and OpenAI asks new enterprise integrations to contact them to be added to a known clients list [documented] app-server#initialization.

Start and turn [verified] (turn 4):
```json
{"method":"thread/start","id":2,"params":{"cwd":"…/projD","model":"gpt-6-luna","approvalPolicy":"on-request","sandbox":"read-only",
 "config":{"mcp_servers":{"gremlet_probe":{"command":"python3","args":["-I","…/mcp_probe_server.py"],"env":{"PROBE_ENV":"from-thread-config"},"required":true}}},
 "developerInstructions":"Always end every final reply with the token [GREMLET-DEV].","serviceName":"gremlet_probe"}}
{"method":"turn/start","id":4,"params":{"threadId":"<tid>","input":[{"type":"text","text":"…"}],"effort":"low"}}
{"id":4,"result":{"turn":{"id":"<turnId>","status":"inProgress","items":[],…}}}
```
The `thread` object (in the `thread/start` result and `thread/started`) has keys `agentNickname, agentRole, attachedToThreadId, canAcceptDirectInput, cliVersion, createdAt, cwd, environments, ephemeral, forkedFromId, gitInfo, historyMode, id, model, modelProvider, name, originator, parentThreadId, path, preview, reasoningEffort, sessionId, source, status, threadSource, turns, …` [verified].

Observed notification order for one turn [verified] `$S/out/d_mcp.jsonl`, `f_steer_queue.jsonl`: `thread/settings/updated` → `thread/status/changed {active}` → `turn/started` → `item/started` + `item/completed` (`userMessage`) → `item/started` (`commandExecution` / `mcpToolCall`) → `thread/tokenUsage/updated` → `account/rateLimits/updated` → `item/completed` (tool) → `item/started` (`agentMessage`) → `item/agentMessage/delta` × n → `item/completed` (`agentMessage`) → `thread/tokenUsage/updated` → `thread/status/changed {idle}` → `turn/completed`. Also seen: `mcpServer/startupStatus/updated`, `turn/moderationMetadata`, `thread/readState/changed`, `account/updated`, `remoteControl/status/changed`, `thread/queue/changed`.

Redacted samples [verified]:
```json
{"method":"item/agentMessage/delta","params":{"threadId":"01a22dfa-…","turnId":"01a22dfa-…","itemId":"msg_046a…","delta":"G"}}
{"method":"item/started","params":{"item":{"type":"commandExecution","id":"exec-6a85…","command":"/bin/zsh -lc 'sleep 6'","cwd":"~/…/projF","processId":"77802","source":"unifiedExecStartup","status":"inProgress","aggregatedOutput":null,"exitCode":null,"durationMs":null,"startedAtMs":…},"threadId":"…","turnId":"…"}}
{"method":"item/completed","params":{"item":{"type":"mcpToolCall","id":"exec-a578…","server":"gremlet_probe","tool":"probe_echo","status":"completed","arguments":{},"readOnlyHint":true,"result":{"content":[{"type":"text","text":"GREMLET-PROBE-42"}],"structuredContent":null,"_meta":null},"error":null,"durationMs":1,…},"threadId":"…","turnId":"…"}}
{"method":"item/completed","params":{"item":{"type":"agentMessage","id":"msg_…","text":"GREMLET-PROBE-42 [GREMLET-DEV]","phase":"final_answer",…},"threadId":"…","turnId":"…"}}
{"method":"thread/tokenUsage/updated","params":{"threadId":"…","turnId":"…","tokenUsage":{"total":{"totalTokens":39797,"inputTokens":39747,"cachedInputTokens":31360,"cacheWriteInputTokens":0,"outputTokens":50,"reasoningOutputTokens":0},"last":{"totalTokens":19932,"inputTokens":19913,"cachedInputTokens":19712,"cacheWriteInputTokens":0,"outputTokens":19,"reasoningOutputTokens":0},"modelContextWindow":258400}}}
{"method":"turn/completed","params":{"threadId":"…","turn":{"id":"…","status":"completed","error":null,"startedAt":1796067693,"completedAt":1796067696,"durationMs":2983,"items":[…],"itemsView":"summary"}}}
{"method":"turn/completed","params":{"threadId":"…","turn":{"id":"…","status":"interrupted","error":null,"items":[],"durationMs":5407}}}
{"method":"turn/completed","params":{"threadId":"…","turn":{"id":"…","status":"failed","error":{"message":"unexpected status 401 Unauthorized: Missing bearer or basic authentication in header, url: https://api.openai.com/v1/responses, …","codexErrorInfo":{"httpConnectionFailed":{"httpStatusCode":401}},"additionalDetails":null}}}}
```
`codexErrorInfo` values include `contextWindowExceeded`, `usageLimitExceeded`, `badRequest`, `unauthorized`, `sandboxError`, `{httpConnectionFailed:{httpStatusCode}}`; an `error` notification with `willRetry:true` means the turn continues [documented] app-server#errors. The item union also includes `reasoning {summary, content}`, `fileChange {changes:[{path, kind, diff}]}`, `plan`, `webSearch`, `contextCompaction`, `dynamicToolCall`, `collabAgentToolCall`, `subAgentActivity` [documented] / [verified].

`exec --json` events: `thread.started {thread_id}`, `turn.started`, `turn.completed {usage}`, `turn.failed`, `item.started|updated|completed`, `error`; item types `agent_message`, `reasoning`, `command_execution`, `file_change`, `mcp_tool_call`, `collab_tool_call`, `web_search`, `todo_list`, `error` [source] `exec/src/exec_events.rs:11-132`; [verified] `$S/out/a_exec.jsonl`, `c_resume_projB.jsonl`:
```json
{"type":"thread.started","thread_id":"01a22df7-c0b4-7c13-ac46-bded8f487429"}
{"type":"turn.started"}
{"type":"item.completed","item":{"id":"item_1","type":"command_execution","command":"/bin/zsh -lc pwd","aggregated_output":"~/…/elsewhere/projB\n","exit_code":0,"status":"completed"}}
{"type":"turn.completed","usage":{"input_tokens":76696,"cached_input_tokens":68480,"cache_write_input_tokens":0,"output_tokens":95,"reasoning_output_tokens":0}}
```
That `usage` is the thread's running total: input 18,986 → 38,051 → 76,696 over three turns, identical to rollout `token_count.info.total_token_usage` [verified].

Resume: `thread/resume {threadId, cwd?, model?, excludeTurns:true}`, history via `thread/turns/list` / `thread/items/list` [verified]. CLI: `codex exec [flags] resume <id> "<prompt>"` [verified]; flags such as `-C` must come before `resume`, otherwise usage error, exit 2 [verified].

Interrupt [verified] turn 8: `turn/interrupt {threadId, turnId}` returned `{}` and `turn/completed status:"interrupted"` followed 10 ms later. The `sleep 30` child was gone (`ps`). No `item/completed` was sent for the in-flight `commandExecution` item.

Steer [verified] turn 6: `turn/steer {threadId, expectedTurnId, input}` while `sleep 6` ran returned `{"turnId":<same turn>}`; the steer text became a second `userMessage` item inside the same turn and the final answer was `DONE STEERED`. A wrong `expectedTurnId` returned `-32600` "expected active turn id 'not-the-turn' but found '<active id>'"; after the turn ended, `-32600` "no active turn to steer" [verified].

Queue [verified] turn 7: `thread/queue/add {threadId, clientUserMessageId:"gremlet-q-1", input}` returned `{"queuedSubmission":{"id":…,"input":…,"clientUserMessageId":"gremlet-q-1"}}`; 13 ms after turn 6 completed the server started a new turn with it (answer `QUEUED`). The queue is durable (`$CODEX_HOME/queue_1.sqlite`, table `queued_items`) and dispatched when the thread goes idle [source] `ext/queue/src/lib.rs:1` ("Durable, storage-neutral user-message queue and idle dispatch"), `ext/queue/src/service.rs:588`. Also `thread/queue/list|update|delete|reorder|start` [verified schema], and `codex queue --thread <id> --message <text> [--resume]` [verified help].

Process model and crash: app-server is long-lived; a loaded thread stays loaded until `thread/unsubscribe` plus a grace period (`thread/closed`) [documented]. SIGKILL of app-server mid-turn [verified, unbilled test in `$S/home2`]: after a restart `thread/turns/list` reports the killed turn as `interrupted` and the thread resumes normally. Everything up to the kill is in the append-only rollout file.

### 3.2 Session storage

`$CODEX_HOME` (default `~/.codex`) contains [verified] `ls ~/.codex`: `auth.json`, `config.toml`, `<profile>.config.toml` (selected by `--profile`), `hooks.json`, `rules/`, `skills/`, `plugins/`, `sessions/YYYY/MM/DD/rollout-*.jsonl`, `archived_sessions/`, `state_5.sqlite`, `thread_history_1.sqlite`, `logs_2.sqlite`, `memories_1.sqlite`, `goals_1.sqlite`, `queue_1.sqlite` (each with `-wal` / `-shm`), `history.jsonl`, `models_cache.json`, `shell_snapshots/`, `thread-writer-locks/`, `log/`, `cache/`, `.tmp/`, `tmp/`, `installation_id`, `version.json`.

- The rollout file is the source of truth: `rollout-<local timestamp>-<threadId>.jsonl`, append-only JSONL. Line types seen [verified]: `session_meta` (keys `id, session_id, timestamp, cwd, runtime_workspace_roots, originator, cli_version, source, thread_source, model_provider, history_mode, base_instructions, context_window, account_scoped, creator_user_id, creator_account_id`), `turn_context` (`turn_id, cwd, approval_policy, sandbox_policy, permission_profile, model, effort, summary, collaboration_mode, multi_agent_version, …`), `response_item` (`message`, `function_call`, `function_call_output`, `reasoning`, `agent_message`, `additional_tools`), `event_msg` (`task_started`, `task_complete`, `item_completed`, `token_count`, `thread_settings_applied`), `token_usage_record`, `world_state`, `inter_agent_communication_metadata`.
- `state_5.sqlite`: `threads` (`id`, absolute `rollout_path`, `cwd`, `source`, `model_provider`, `model`, `reasoning_effort`, `tokens_used`, `agent_role/agent_path/agent_nickname`, creator ids, `history_mode`, …), `thread_spawn_edges(parent_thread_id, child_thread_id, status)`, `thread_dynamic_tools`, `projects` [verified `.schema`].
- `thread_history_1.sqlite` (`thread_turns`, `thread_items`) is a projection of the rollout (`rollout_ordinal`, `rollout_byte_offset`, `thread_history_projection_state.next_rollout_byte_offset`) [verified `.schema`]. In a fresh home it was empty until `thread/resume`, then rebuilt from the file [verified].
- Lookup by id: DB row first (checked against the file's `session_meta.id`), then a filename scan of `$CODEX_HOME/sessions` / `archived_sessions` [source] `rollout/src/list.rs:1290-1460`.
- Key: thread UUID (v7). `cwd` is stored but is not part of the key; `exec resume --last` filters by cwd unless `--all` [verified help].

Cross-path / cross-home restore (check c) works by copying one file [verified]:
1. Turns 1-2 in `$S/projA`; copied the rollout to `$S/export/`.
2. Unbilled: `CODEX_HOME=$S/home2` (empty dir, no credentials), file placed at `home2/sessions/2026/11/30/<same name>`. `thread/read` by id worked; `thread/list` stayed empty; `thread/turns/list` was empty before and complete after `thread/resume {threadId, cwd:"$S/elsewhere/projB"}`. A turn then failed with 401 (no credentials).
3. Paid (turn 3): `codex delete --force <id>` (removed the file and DB rows), copied the export back into `~/.codex/sessions/2026/11/30/`, then `codex exec --json -C $S/elsewhere/projB … resume <id> "Run pwd …"`. The shell ran in `…/elsewhere/projB` and the model recalled the turn-1 answer (`OK`). The DB row was re-created with the new `cwd`.

What does not move cleanly:
- Absolute paths in history: in that 2-turn session the old project path is in `session_meta.cwd/runtime_workspace_roots`, `turn_context.cwd`, `thread_settings_applied`, the `<environment_context><cwd>` user message and `world_state`; the home path appears 12 times in messages (skills list, instructions) [verified count]. Tool outputs will contain old paths too. The new cwd is applied on resume, but the model still sees the old paths in history [inferred].
- `thread/resume.path` ("[UNSTABLE] Specify the rollout path to resume from") pointing outside `CODEX_HOME` returned `-32600` "no rollout found for thread id …" [verified]. Import by placing the file under `sessions/`.
- Provider binding: a thread resumed under another model provider fails with `-32600`, `data.type:"modelProviderMismatch"`; `thread/fork` is the documented escape [documented] app-server#start-or-resume.
- Account binding: rollouts record `creator_user_id/creator_account_id`. `thread/list {currentAccountOnly:true}` hides other accounts' threads; "Direct access by thread ID remains available" [source] `codex-rs/app-server/README.md:30`. A hard refusal ("This thread was created with a different ChatGPT account or workspace. Sign in with the original account to resume it.") exists only behind feature `cli_resume_account_check` (default false, under development) and only for clients named `codex-tui` / `codex_exec` [source] `app-server/src/request_processors/thread_resume_account.rs`; [verified] `codex features list`.
- Encrypted reasoning: requests include `reasoning.encrypted_content` [source] `core/src/client.rs:1336`, so reasoning items in rollouts are opaque server-decryptable blobs. Whether another account or org accepts them on resume: [not verified] (needs a second account).
- Subagent task messages are stored as `encrypted_content` [verified] (3.3).
- Side stores that do not travel with the file: `queue_1.sqlite` (pending queued messages), `goals_1.sqlite`, `memories_1.sqlite`, thread names and sections [verified schema; impact inferred]. Dynamic tools are also kept in rollout metadata [documented].
- Optional rollout compression (`rollout/compress`, `features.local_thread_store_compression`) writes compressed files that every client sharing the home must read [source] `codex-rs/app-server/README.md:372`. Keep it off for sync.
- `thread/fork {threadId}` creates a new thread id from stored history with `forkedFromId` set [verified in home2].

Relocation: `CODEX_HOME=<existing dir>` relocates everything including auth; a missing dir is fatal ("CODEX_HOME points to … but that path does not exist") [verified]. `CODEX_SQLITE_HOME` / `sqlite_home` moves the SQLite DBs, `log_dir` moves logs [source] / [documented]. `--ephemeral` / `thread/start.ephemeral` persists nothing [documented]. `--ignore-user-config` skips `$CODEX_HOME/config.toml` but keeps auth [verified help].

### 3.3 Subagents

- Built-in roles `default`, `worker`, `explorer`; custom roles from `~/.codex/agents/*.toml` (personal), `.codex/agents/*.toml` (project, trusted only), or `[agents.<name>] description=…, config_file=…, nickname_candidates=[…]` in any config layer [documented] subagents; [source] `config/src/config_toml.rs:844`, `agent-roles/src/loader.rs`. Role file fields: required `name`, `description`, `developer_instructions`; optional `model`, `model_reasoning_effort`, `model_reasoning_summary`, `model_verbosity`, `[features] shell_tool/apps/plugins/memories/request_permissions_tool = false`, `skills.config` [documented]. `sandbox_mode`, `approval_policy`, `model_provider` and `mcp_servers` in a role file are ignored; subagents inherit the parent's [documented].
- Per session [verified] turn 5: `thread/start.config = {"agents":{"echoer":{"description":"…","config_file":"$S/roles/echoer.toml"}}}`. The lead called `spawn_agent {"agent_type":"echoer","task_name":"echoer","message":…,"fork_turns":"none"}` then `wait_agent {"timeout_ms":3600000}`. Prefer this route over project `.codex/` files, because those need project trust and `--trust` writes trust into the user config.
- Multi-agent v2 tools: `spawn_agent`, `send_message`, `followup_task`, `wait_agent`, `list_agents`, `interrupt_agent`, `close_agent` [source] `core/src/tools/handlers/multi_agents_v2/`. Settings `agents.enabled`, `max_concurrent_threads_per_session`, `default_subagent_model`, `default_subagent_reasoning_effort`, `interrupt_message` [documented].
- Lead's event stream [verified] `$S/out/e_subagent.jsonl`:
```json
{"method":"item/started","params":{"item":{"type":"subAgentActivity","kind":"started","agentThreadId":"01a22dfa-b481-…","agentPath":"/root/echoer","model":"gpt-6-luna","reasoningEffort":"low","id":"call_0ae9…"},"threadId":"<lead>"}}
{"method":"turn/started","params":{"threadId":"01a22dfa-b481-…","turn":{"id":"…","rootTurnId":"<lead turn id>","status":"inProgress"}}}
{"method":"item/completed","params":{"item":{"type":"agentMessage","text":"ECHOER-PONG",…},"threadId":"01a22dfa-b481-…"}}
{"method":"item/completed","params":{"item":{"type":"subAgentActivity","kind":"completed","agentThreadId":"01a22dfa-b481-…","agentPath":"/root/echoer"}}}
{"method":"item/completed","params":{"item":{"type":"collabAgentToolCall","tool":"wait","status":"completed","senderThreadId":"<lead>","receiverThreadIds":[],"prompt":null,"agentsStates":{}}}}
```
  The child turn's `rootTurnId` equals the lead's turn id, so attribution is exact. `thread/loaded/list` returns both ids.
- Storage [verified]: the child has its own `rollout-…-<childId>.jsonl` with `session_meta.source = {"subagent":{"thread_spawn":{"parent_thread_id","depth":1,"agent_path":"/root/echoer","agent_nickname":"Hegel","agent_role":"echoer"}}}`; a `state_5.threads` row with `agent_role/agent_path/agent_nickname`; and `thread_spawn_edges(parent, child, "open")`. The child transcript holds its own work (messages, tool calls, outputs, token counts), but **the task text the lead sent is stored only as `{"type":"encrypted_content","encrypted_content":"gAAAA…"}`**, both in the lead's `spawn_agent` arguments and in the child's `agent_message`. The child's answer returns to the lead in plaintext (`Message Type: FINAL_ANSWER … Payload: ECHOER-PONG`). `thread/delete` (`codex delete`) on the lead also deleted the child [verified].

### 3.4 Tool injection

- Per-thread MCP [verified] turn 4: `thread/start.config.mcp_servers.<id>` with `command`, `args`, `env` (the server saw `PROBE_ENV=from-thread-config`) and `required:true` (thread start fails if the server fails). The server received `initialize`, `notifications/initialized`, `tools/list`, `tools/call`. Startup is reported by `mcpServer/startupStatus/updated {name, status:"starting"|"ready"}`; `mcpServerStatus/list {threadId}` lists it. CLI equivalent `-c 'mcp_servers.<id>.command="…"' -c 'mcp_servers.<id>.args=[…]'` [documented]. Nothing was written to `config.toml` (hash unchanged) [verified].
- HTTP: `url`, `http_headers`, `env_http_headers` (header value from an env var), `bearer_token_env_var`, `http_headers_helper` (a command printing JSON headers), `oauth.*`, `auth = "oauth"|"chatgpt"` [documented] config-reference; [not verified].
- Permissions: per server `default_tools_approval_mode`, per tool `tools.<tool>.approval_mode`, values `auto|prompt|writes|approve`; `enabled_tools` / `disabled_tools`; `tool_timeout_sec` (default 60), `startup_timeout_sec` (default 10) [documented]. Not settable per subagent [documented].
- User-level MCP servers and plugins still load into every session (several of the machine's own user-level servers and apps appeared) [verified stderr and `mcpServerStatus/list`]. To isolate: a dedicated `CODEX_HOME` per member with a minimal `config.toml`, or `-c mcp_servers.<id>.enabled=false` per known server, or `--ignore-user-config` for `exec` [inferred].
- Built-ins: `features.shell_tool=false`, `web_search="disabled"`, `features.apps=false`, `features.plugins=false`, `agents.enabled=false`, `skills.bundled.enabled=false` [documented]. Client-implemented tools: `thread/start.dynamicTools` with server request `item/tool/call` (experimental) [documented].

### 3.5 Accounts

- Login: browser OAuth (`codex login`, localhost callback on port 1455), device code (`codex login --device-auth`, beta, must be enabled in ChatGPT security settings), `--with-api-key` (stdin), `--with-access-token` (Enterprise Codex access token, stdin) [verified help]; [documented] auth. Over app-server: `account/login/start {type:"chatgpt"|"chatgptDeviceCode"|"apiKey"}` → `verificationUrl` + `userCode`, then `account/login/completed` and `account/updated {authMode, planType}` [documented]. Not run (rule).
- Storage: default `cli_auth_credentials_store = "file"` → `$CODEX_HOME/auth.json`, mode `-rw-------`, top-level keys `OPENAI_API_KEY, auth_mode, last_refresh, tokens` [verified `jq 'keys'`, `stat`]. `keyring` / `auto`: macOS Keychain or Linux Secret Service, service `Codex Auth`, account `cli|<first 16 hex chars of sha256(canonical CODEX_HOME)>` [source] `login/src/auth/storage.rs:302-320`; `ephemeral` keeps it in memory [documented]. Linux uses the same file default [source].
- Several accounts on one machine: one `CODEX_HOME` per member [verified: `account/read` in a fresh home → `{"account":null,"requiresOpenaiAuth":true}`]; the keyring entry is per `CODEX_HOME` as well [source]. ChatGPT tokens refresh in place when `last_refresh` is older than about 8 days or on a 401 [documented] ci-cd-auth, so each home must be writable and used by one machine at a time ("only one machine or serialized job stream will use a given `auth.json` copy").
- API key: `codex login --with-api-key`; `CODEX_API_KEY` for `exec` / `review` / TS SDK [documented] noninteractive. The standalone `codex app-server` does not read `CODEX_API_KEY` [source] `app-server/src/config_manager.rs:438`; use `account/login/start {type:"apiKey"}` with `cli_auth_credentials_store="ephemeral"` to avoid persisting the key [inferred].
- Identity without reading the token [verified]: `codex login status` → `Logged in using ChatGPT`; `account/read {refreshToken:false}` → `{"account":{"type":"chatgpt","email":"<redacted>","planType":"<plan>","workspaceName":null},"userId":"<redacted>","requiresOpenaiAuth":true,"workspaceRouting":{…}}`.
- Limits [verified] `account/rateLimits/read` (no turn needed):
```json
{"ordinaryUsageAllowed":true,"rateLimits":{"limitId":"codex","primary":{"usedPercent":0,"windowDurationMins":10080,"resetsAt":<epoch s>},"secondary":null,"credits":{"hasCredits":false,"unlimited":false,"balance":"0"},"spendControlReached":false,"planType":"<plan>","rateLimitReachedType":null},"rateLimitsByLimitId":{"codex":{…}},"rateLimitResetCredits":{…}}
```
  The same snapshot is pushed as `account/rateLimits/updated` after each model request and written to rollouts as `token_count.rate_limits {limit_id, primary:{used_percent, window_minutes, resets_at}, secondary, plan_type, rate_limit_reached_type}` [verified]. Hitting a limit fails the turn with `codexErrorInfo: "usageLimitExceeded"` [documented]; a turn already running may finish "subject to fair use limits" [documented] pricing. `account/usage/read` returns daily token buckets (ChatGPT auth only) [documented]. The test account showed only a weekly (10080 min) window; "Pro plans currently have no five-hour limit" [documented] pricing.
- Terms and docs on automated use of a ChatGPT login (all read 2026-11-30):
  - "App-server authentication has never been permitted for commercial or hosted services. We launched Sign in with ChatGPT to support these use cases" (https://developers.openai.com/codex/app-server, Auth endpoints).
  - "Use API key authentication for programmatic Codex CLI workflows, such as CI/CD jobs. Don't expose Codex execution in untrusted or public environments." (https://developers.openai.com/codex/auth)
  - "API keys are the right default for automation because they are simpler to provision and rotate. Use this path only if you specifically need to run as your Codex account." and "Do not use this workflow for public or open-source repositories." (https://developers.openai.com/codex/noninteractive)
  - "The right way to authenticate automation is with an API key." and "This is an advanced workflow for enterprise and other trusted private automation." (https://developers.openai.com/codex/auth/ci-cd-auth)
  - "Access tokens are intended for trusted scripts, schedulers, and private CI runners." (https://developers.openai.com/codex/auth, Codex access tokens)
  - "You may not share your account credentials or make your account available to anyone else and are responsible for all activities that occur under your account." Prohibited uses include "Automatically or programmatically extracting data or Output" and "circumventing any rate limits or restrictions" (https://openai.com/policies/terms-of-use/)

  Reading [inferred]: a member running Codex on their own worker under their own ChatGPT login for private work fits the documented "trusted private automation" path; a hosted or commercial service driving app-server with members' ChatGPT logins is the case OpenAI says was "never permitted". This needs a legal call before Gremlet relies on subscription logins.

### 3.6 Permission prompts

- Modes: `approvalPolicy` = `on-request` | `never` | `{granular:{sandbox_approval, rules, mcp_elicitations, request_permissions, skill_approval}}`; `sandbox` = `read-only` | `workspace-write` | `danger-full-access`, or `sandboxPolicy` objects, or named permission profiles; `approvalsReviewer` / `--approve-for-me` routes approvals to an automatic reviewer [documented] config-reference, app-server; [verified help]. `untrusted` is retired [documented].
- App-server asks the client through server→client JSON-RPC requests: `item/commandExecution/requestApproval {threadId, turnId, itemId, reason?, command?, cwd?, proposedExecpolicyAmendment?, networkApprovalContext?, availableDecisions?}` → reply `{"decision":"accept"|"acceptForSession"|"decline"|"cancel"|{"acceptWithExecpolicyAmendment":{…}}}`; `item/fileChange/requestApproval` (same decisions, no amendment); `item/permissions/requestApproval` → `{permissions:<granted subset>, scope:"turn"|"session"}`; `mcpServer/elicitation/request` → `{action:"accept"|"decline"|"cancel", content}`; `item/tool/requestUserInput` (carries `autoResolutionMs`); `serverRequest/resolved` confirms [documented] app-server#approvals; schemas [verified] `$S/schema/*Approval*.json`. No prompt arose in my probes, so the round trip is [not verified].
- `codex exec` rejects every approval request ("command execution approval is not supported in exec mode") [source] `exec/src/lib.rs:2406-2504`; with `never`, failures go straight back to the model [verified help].
- Hooks: `PermissionRequest` can allow, deny, or defer to the normal prompt; also `PreToolUse`, `PostToolUse`, `SubagentStart/Stop`, `Stop`, `Interrupt`, … from `hooks.json` or inline `[hooks]` config (hook trust required unless `--dangerously-bypass-hook-trust`) [documented] hooks.
- Nobody answers: I found no approval timeout in the app-server source, so the turn waits; pending requests are cleared with `serverRequest/resolved` on interrupt or turn end [documented for requestUserInput; inferred for approvals]. For subagents in non-interactive flows, "an action that needs new approval fails and Codex surfaces the error back to the parent workflow" [documented] subagents.

## 4. Adapter notes for Gremlet

Process model: one `codex app-server --listen stdio://` per (worker, member), with `CODEX_HOME=<per-member home>` owning a minimal Gremlet-written `config.toml` (no user MCP servers, `notify` unset), `initialize` with `clientInfo.name="gremlet"` and `experimentalApi:true`. Keep the process alive across turns and issues; restart is safe (rollouts are append-only, killed turns come back as `interrupted`).

| Contract | Implementation |
|---|---|
| start | `thread/start {cwd, model, approvalPolicy, sandbox, developerInstructions, config:{mcp_servers, agents}, serviceName}`; store `thread.id` |
| resume | ensure the rollout file is present (see import), `thread/resume {threadId, cwd, excludeTurns:true}`, then `turn/start` |
| deliver message | idle: `turn/start`; running and "steer": `turn/steer {expectedTurnId}`; running and "queue": `thread/queue/add` (runs automatically on idle) |
| interrupt | `turn/interrupt {threadId, turnId}`; on `turn/completed` close every item that got `item/started` but no `item/completed` |
| stream events | map `item/started` / `item/completed` by `item.type`; deltas `item/agentMessage/delta`, `item/reasoning/*`; route by `threadId` (lead vs child) and `turn.rootTurnId` |
| usage | sum `thread/tokenUsage/updated.last` per turn; do not use `exec` cumulative numbers as per-turn values |
| end reason | `turn/completed.turn.status` plus `error.codexErrorInfo`; `usageLimitExceeded` → limit state |
| session export | after each turn, upload `rollout-*.jsonl` of the lead and of every child found via `subAgentActivity.agentThreadId` (append-only, so sync by byte offset) |
| session import | write the file to `$CODEX_HOME/sessions/YYYY/MM/DD/<original file name>`, then `thread/resume {threadId, cwd:<new path>}`; do not rely on `thread/resume.path` |
| roster sync | write one role TOML per roster entry into a per-team directory; pass `config.agents.<name> = {description, config_file:<absolute path>}` on `thread/start` and `thread/resume`; instructions in `developer_instructions`, model and effort in the file; tool limits only via `[features]` and `skills.config` |
| report which subagent did what | `subAgentActivity.agentThreadId/agentPath`, child `turn.rootTurnId`, `state_5.threads.agent_role` |
| MCP injection | `config.mcp_servers.gremlet = {command, args, env}` or `{url, http_headers / env_http_headers}`, with `required:true` |
| permission bridge | answer the server requests from the platform UI; for unattended runs use `approvalPolicy:"never"` inside a sandbox, or a `PermissionRequest` hook |
| account selection | pick `CODEX_HOME` per member; `account/read` before each run |
| limit detection | `account/rateLimits/read` before a run; watch `account/rateLimits/updated` (`usedPercent`, `resetsAt`, `rateLimitReachedType`, `spendControlReached`) |

Requirements this harness cannot fully meet, and the nearest option:
- RUN-10 (full subagent transcripts): the lead→subagent task text is encrypted at rest and not surfaced in events. Nearest: the child's own items and its answer are plaintext; have the lead restate tasks in visible text, or route delegation through a Gremlet MCP tool so Gremlet records the task itself [inferred].
- RUN-10 reasoning: only reasoning summaries are readable; raw reasoning is `encrypted_content`.
- AGT-18 per-subagent tools, MCP servers, sandbox: role files can only disable feature groups and skills; MCP servers and sandbox are session-wide. Nearest: give the team the union of tools and enforce per-role limits inside the Gremlet MCP server using the calling thread id, which Gremlet learns from events [inferred].
- AGT-8 / WRK-12 across accounts or providers: a provider change gives `modelProviderMismatch` (use `thread/fork`); acceptance of encrypted reasoning under another account is [not verified]; restored history keeps the old absolute paths.
- AGT-9 cost: no USD values; compute from tokens for API-key members, report `usedPercent` for ChatGPT plans.
- AGT-4 / WRK-5 for hosted or commercial use: see the quotes in 3.5; API keys or Enterprise Codex access tokens are the documented automation credentials.

## 5. What I could not verify

- A real approval prompt round trip (no paid turn left; the read-only MCP tool and the `never` policy produced none).
- HTTP MCP with headers; parallel and nested subagents; reasoning summary events (effort `low`, summary `none`).
- Resume under a different ChatGPT account, and whether encrypted reasoning or subagent payloads are accepted by another account or org (needs a second signed-in account; signing in is forbidden here).
- Device-code and browser login flows (rule: no login commands).
- Cross-OS restore (macOS only); Linux keyring behavior is from source only.
- Why `thread/resume.path` returned "no rollout found" (unstable field; the stable file layout worked).
- The Terms of Use effective date (not present in the fetched HTML).

## 6. Probe log

Paid turns, all `gpt-6-luna` at effort `low`, cwd under `$S`, with `-c notify=[] --disable hooks` so the owner's notify command and hooks did not run:

1. `codex exec --json --skip-git-repo-check -m gpt-6-luna -c model_reasoning_effort='"low"' -s read-only "Reply with the single word OK."` in projA: headless start.
2. `codex exec resume --json … <id> "Reply with the single word AGAIN."` in projA: resume by id.
3. `codex exec --json -C $S/elsewhere/projB … resume <id> "Run pwd. Then reply …"`: cross-path restore after delete and re-import.
4. app-server `thread/start` + `turn/start` in projD: per-thread MCP and `developerInstructions`.
5. app-server in projE: inline subagent role `echoer` (one lead turn plus one child turn).
6. app-server in projF: `turn/steer` during `sleep 6`.
7. same thread: queued message auto-run via `thread/queue/add`.
8. app-server in projF2: `turn/interrupt` during `sleep 30`.

Unbilled: two `turn/start` attempts under `CODEX_HOME=$S/home2` without credentials (401; one of them killed with SIGKILL). Free reads: `account/read`, `account/rateLimits/read`, `model/list`, `config/read`, `codex login status`.

Files my probes created in `~/.codex`, all removed with `codex delete --force <id>` (file, `state_5` / `thread_history_1` rows, and the child thread): `sessions/2026/11/30/rollout-2026-11-30T20-39-01-01a22df7-…jsonl`, `…T20-41-30-01a22dfa-07bf-…`, `…T20-42-10-01a22dfa-a54b-…`, `…T20-42-14-01a22dfa-b481-…` (child), `…T20-43-31-01a22dfb-e26e-…`, `…T20-43-55-01a22dfc-3ea0-…`. Checked afterwards: no matching files; 0 rows in `threads`, `thread_spawn_edges`, `thread_turns`, `thread_items`, `queued_items`; `threads` count back to 30; SHA-256 of `config.toml`, `hooks.json`, `auth.json` unchanged.

Left in place (runtime state any Codex run writes; not safe to delete): new rows in `logs_2.sqlite`, SQLite `-wal` / `-shm` files for `goals_1`, `queue_1`, `logs_2`, a refreshed `models_cache.json` and `cache/codex_apps_*`.
