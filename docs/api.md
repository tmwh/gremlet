# The API and the toolset

Gremlet serves one registry of operations in two shapes, and every surface is that registry: the REST API under `/v1`, the toolset a harness's agent calls, the `gremlet` command line, and the web client itself. An operation is defined once, with its input and output schemas, the capability group it belongs to, the roles and scopes that may call it, and where it is exposed; the registry then generates the routes, `api/openapi.json`, `api/tools.json`, the audit row each call writes, and the change-feed row the SSE stream carries. A new operation that is not in `api/tools.json` reaches no agent, and a token that does not name it refuses with `session_required`, so the two documents are the whole contract.

This page is the reference for calling Gremlet directly: the conventions every operation shares, the scope each token needs, the errors, the cursor on every list, and the catalogue with the capability map the specification asks for in MCP-13 — what a person does, where they do it in the interface, and what an agent, a script or a test calls instead.

## Conventions

Every operation shares four things.

**The organization.** Every request names the organization it is made in with the `Gremlet-Organization` header, as an organization id (`org_…`), and it is required. The instance decides what the caller may see inside that organization from their role and their grants, never from the header.

**Authentication.** Three credentials, and only the third is for scripts. A signed-in session lives in the `__Host-gremlet_session` cookie and is what the web app uses. A bearer token from `POST /v1/sessions` (`client: cli` or `native`) or from the CLI's device sign-in is what the CLI and the desktop app use; a web session lasts fourteen days, a CLI or native one ninety. A personal access token is what a script, a CI job or an external MCP client uses: it acts as the member who made it, within its audiences and its scopes, and never beyond that member's role at the time of each call. Only a signed-in session creates, lists or revokes one, and its value is shown once and stored only as a hash.

**Scopes.** Nine scopes bound what a personal access token may call. A scope the member's role does not hold cannot be granted, and every call is checked against the role again when it is made, so a demotion narrows a token that already exists. Two kinds of operation need a scope beyond their own capability group: the elevated ones — creating, changing and moving teams and agents, hiring, moving a team between workers, fetching a project's repositories onto a worker — and the admins-only ones, which are projects, repositories and their intake, and budgets and prices.

| Scope | What it lets a token call | Held by |
| - | - | - |
| `read` | Every read, within what you may see. | Everyone |
| `issues` | Issues, comments, attachments, deliverables, rules, memory, Drives, holds, stopping runs and ending a run without its worker, notifications, and your own tokens. | Everyone |
| `workers` | Where teams run: moving a team's or an issue's work to another worker, removing your own workers, and, as an owner or admin, pools and fetching a project's repositories onto a worker. Elevated. | Everyone |
| `projects.manage` | Creating, changing and archiving projects, their repositories and their intake. | Owners and admins |
| `teams.manage` | What teams may do: teams, agents, their grants, tools, repository access, responsible member, templates. Elevated. | Everyone |
| `accounts.manage` | Reading workers' harness logins and the organization's keys, never their values. | Everyone |
| `budgets.manage` | Setting budgets and model prices. | Owners and admins |
| `usage.read` | Reading budgets, prices and what runs used. | Everyone |
| `staffing` | Drafting and submitting hires, which make teams, and dismissing hired teams. Elevated. | Everyone |

`GET /v1/api-tokens/scopes` reports the same list with what each scope covers and whether your role holds it now, which is what the Tokens page shows when a person ticks scopes. An operation that changes what teams may do or where they run needs its elevated scope whatever its group: `agent.add` and its kind need `teams.manage`, `hire.submit` needs `staffing`, `relocation.start` needs `workers`. `run.force_end` is not elevated: whoever may stop a run may end it without its worker, so it needs `issues`, as `run.stop` does.

**Errors.** Every failure is an RFC 9457 problem document with a `type`, a `title`, a `status`, a human `detail`, and one stable `code` from ten: `invalid_input`, `unauthenticated`, `forbidden`, `session_required`, `not_found`, `conflict`, `rate_limited`, `try_again`, `outcome_unknown`, `internal`. `invalid_input` names each bad field with the form it expects and never repeats a secret. `session_required` is the one to watch in a script: it means the credential may not call this operation at all — a personal access token reaching an operation made for a signed-in person, such as creating an invitation or setting a budget — and no scope fixes it. `rate_limited` carries `Retry-After` in seconds, and `try_again` and `outcome_unknown` are the two a caller must treat as safe to retry: the first wrote nothing, the second may have written and the next call should check before it repeats.

## Lists and cursors

Every list pages with `cursor` as its input and `next_cursor` in its reply, and an empty or absent `next_cursor` is the end. A cursor names what came before, so the rows never repeat and never shift under an insert; a list that a run writes to while you page it shows each row once. Most lists stop at 100 rows a page and take at most 200 where a single issue's own items are read at once; `usage.summary` stops at 500 groups, and `ask.list` at 200 rows for the whole organization.

## The catalogue

Every operation the platform serves, by capability group. **Surfaces**: `all` means the REST API, the remote MCP server, an injected run's toolset, and the `gremlet` CLI; `api, mcp, cli` means the operation changes something a run's own agent must not decide for itself; `toolset` means it exists only inside a run, with no REST route, because only a run makes it — asking its responsible member, waiting, reporting its outcome, and opening or merging the pull request its branch became. The rows are the whole toolset a harness sees, and `api/tools.json` is the same list in machine form, with each operation's input schema as its harness gets it.

### issues

| Operation | Route | Surfaces | What it does |
| - | - | - | - |
| `agent.get` | GET /v1/agents/{agent_id} | all | Returns one agent of a team the caller can see. |
| `agent.list` | GET /v1/teams/{team_id}/agents | all | Lists the agents of a team: the lead first, then the subagents by position. |
| `approval.get` | GET /v1/approvals/{id} | api, mcp, cli | Returns one approval: the stored call with its exact arguments and their hash, the gate that stopped it, who may decide, the decision, and what the call returned once it ran. |
| `approval.list` | GET /v1/approvals | api, mcp, cli | Lists the approvals of one issue, or of every issue you can see, pending first and newest within each group. |
| `ask.approval` | — | toolset | Stores a call to another tool for the issue's responsible member to approve, and returns the approval. |
| `ask.get` | GET /v1/asks/{id} | api, mcp, cli | Returns one ask: what the team asked, the answers it offers and what each will do, who may answer, and the answer once given. |
| `ask.list` | GET /v1/asks | api, mcp, cli | Lists the asks of one issue, or of every issue you can see, newest first, at most 200. |
| `ask.manual_step` | — | toolset | Asks the issue's responsible member to do a step only a person can do, such as signing in or pressing a button elsewhere, with an optional command to run, and returns the ask. |
| `ask.question` | — | toolset | Asks the issue's responsible member a question, with answers to choose from that each say what they will do, or for a free answer, and returns the ask. |
| `ask.secret` | — | toolset | Asks the issue's responsible member for a secret and returns the ask. |
| `ask.withdraw` | — | toolset | Withdraws an open ask of this run's issue, when it is no longer needed or should be asked differently, and returns it. |
| `attachment.add` | POST /v1/issues/{issue}/attachments | all | Stores a file of at most 10 MiB and attaches it to an issue, or to one of its comments with comment_id. |
| `attachment.list` | GET /v1/issues/{issue}/attachments | all | Lists the files attached to an issue and to its comments, oldest first, without their content. |
| `attachment.read` | GET /v1/attachments/{attachment_id} | all | Returns an attachment with its content, base64 encoded, to any member who can see its issue. |
| `comment.add` | POST /v1/issues/{issue}/comments | all | Adds a comment to an issue as the caller and returns it as the receipt. |
| `comment.cancel` | POST /v1/comments/{comment_id}/cancel | api, mcp, cli | Withdraws the caller's own comment while it is still pending: no run will take it. |
| `comment.list` | GET /v1/issues/{issue}/comments | all | Lists an issue's comments, oldest first, each with its author, delivery, delivery state, and mentions. |
| `comment.update` | POST /v1/comments/{comment_id}/update | api, mcp, cli | Edits the text or the delivery of the caller's own comment while it is still pending, which is what the strip of undelivered messages above the composer offers. |
| `context.effective` | GET /v1/context/effective | all | Compiles, without starting a run, the context a team's lead and each roster entry would receive: every rule that applies in delivery order with its owner, source, version, selector, load mode, size, and whether it replaced a broader rule or was demoted to the index because the always text was over its limit; and every rule that does not apply with the reason. |
| `deliverable.get` | GET /v1/deliverables/{id} | all | Returns a deliverable with every review, newest first, and for a document its raw text and the text it replaces, for a rendered preview and a rendered diff. |
| `deliverable.list` | GET /v1/issues/{issue}/deliverables | all | Lists what was submitted on an issue for review, newest first, each with its state and its newest review. |
| `deliverable.submit` | POST /v1/issues/{issue}/deliverables | all | Submits what the issue's work produced for review: a pushed branch, a document in a repository, or a link. |
| `deliverable.withdraw` | POST /v1/deliverables/{id}/withdraw | all | Takes back a deliverable that waits for review. |
| `drive.delete` | POST /v1/drive/file/delete | all | Deletes a Drive file: it leaves listings, and its versions stay for a person to read and restore. |
| `drive.history` | GET /v1/drive/file/history | all | Lists a Drive file's versions, newest first: who wrote each, when, its size and hash, the version a restore copied, and the newer version a run's write-back replaced. |
| `drive.list` | GET /v1/drive | all | Lists the files of a Drive by path, with their current versions and without their content. |
| `drive.read` | GET /v1/drive/file | all | Returns a Drive file with its content, at its current version or the version asked for: as text when it is UTF-8, otherwise base64 encoded. |
| `drive.restore` | POST /v1/drive/file/restore | api, mcp, cli | Adds a new version of a Drive file with the content of an earlier one; nothing is rewritten, and a deleted file comes back. |
| `drive.usage` | GET /v1/drive/usage | all | Returns the bytes a Drive keeps, to anyone who may read it, or with no scope the bytes every Drive of the organization keeps, to owners and admins, with the quota the operator set for them together, if any. |
| `drive.write` | POST /v1/drive/file | all | Writes a file of 1 byte to 10 MiB into a Drive as its next version; a new path makes a file, and a deleted file comes back. |
| `hold.list` | GET /v1/holds | all | Lists the holds that stop work, active ones first, on the whole organization or on one issue, team, or project. |
| `hold.place` | POST /v1/holds | all | Places a hold: the held issue, team, project, or the whole organization starts no runs until it is released with hold.release. |
| `hold.release` | POST /v1/holds/{hold_id}/release | all | Releases a hold, whatever placed it: a person's stop or pause, a managing team's pause, a budget, or the no-progress guard. |
| `issue.assign` | POST /v1/issues/{issue}/assign | all | Assigns an issue to exactly one team of its project, or to one member, and returns it; a team in another project is refused, since the issue would belong to that project: move it first with issue.move. |
| `issue.assignments` | GET /v1/issues/{issue}/assignments | all | Lists every change of an issue's assignee, newest first, with how it was made: by a person, by a team, by a routing rule (its position and labels then), to the project's intake team, or by a send-back to intake with its comment. |
| `issue.create` | POST /v1/issues | all | Creates an issue and returns it with its key. |
| `issue.discard_leftover` | POST /v1/issues/{issue}/leftovers/{checkpoint}/discard | api, mcp, cli | Discards a leftover checkpoint (see issue.session): it is no longer offered, and retention removes it once no checkpoint builds on it. |
| `issue.get` | GET /v1/issues/{issue} | all | Returns one issue by its identifier or by any key it has had: a key from before the issue moved to another project, or from before its project's prefix changed, finds the issue, which comes back with its current key. |
| `issue.list` | GET /v1/issues | all | Lists the issues of the current organization that the caller can see and that are not archived, newest first, filtered by project, team, member, status or status type, priority, label, parent, or unread state. |
| `issue.send_back` | POST /v1/issues/{issue}/send_back | all | Sends an issue that is not the assigned team's work back to its project's intake team, with a comment saying why, and returns it. |
| `issue.session` | GET /v1/issues/{issue}/session | all | Returns the team sessions of an issue with their agents (the lead and each subagent instance, and who started whom) and every run with its attempts, state, and outcome. |
| `issue.take_leftover` | POST /v1/issues/{issue}/leftovers/{checkpoint}/take | api, mcp, cli | Makes a leftover checkpoint (see issue.session) the issue's latest checkpoint, stored again under a new identifier as a person's checkpoint, so its next run starts from what that worker still held. |
| `issue.transcript` | GET /v1/issues/{issue}/transcript | all | Returns the durable events of an issue in order, across every run and every agent: what each agent was told, said, reasoned, and did, and what the platform noted. |
| `issue.update` | POST /v1/issues/{issue}/update | all | Changes an issue's title, description, status, priority, parent, due date, labels, or responsible member and returns it. |
| `issue_relation.add` | POST /v1/issues/{issue}/relations | all | Records that one issue blocks another, or that two issues are related, and returns the first issue with its relations. |
| `issue_relation.remove` | POST /v1/issues/{issue}/relations/remove | all | Removes a blocks or relates relation and returns the first issue with its remaining relations. |
| `label.list` | GET /v1/labels | all | Lists every label an issue of the current organization has had, by name. |
| `member.list` | GET /v1/members | all | Lists the active members of the current organization by name: the identifier that comments, runs, and accounts name them by, their display name, and their role. |
| `memory.delete` | POST /v1/memory/{key}/delete | all | Archives a team's memory entry: it leaves the lead's index from the next run, and its versions stay for a person to restore. |
| `memory.get` | GET /v1/memory/{key} | all | Returns a team's memory entry by key with its body, at its current version or the version asked for. |
| `memory.list` | GET /v1/memory | all | Lists a team's memory entries, newest first, with their keys and one-line descriptions and without their bodies; read a body with memory.get. |
| `memory.write` | POST /v1/memory/{key} | all | Creates a team's memory entry, or adds the next version of the entry with the same key; a deleted entry comes back. |
| `organization.get` | GET /v1/organization | all | Returns the organization this call is made in: its name, its slug, and the prefix of its issue keys. |
| `project.get` | GET /v1/projects/{project_id} | all | Returns one project of the current organization with its repositories. |
| `project.list` | GET /v1/projects | all | Lists the projects of the current organization that the caller can see, newest first, without the archived ones unless asked. |
| `project_intake.get` | GET /v1/projects/{project_id}/intake | all | Returns a project's intake team and its routing rules in order. |
| `project_repository.list` | GET /v1/projects/{project_id}/repositories | all | Lists the repositories attached to a project, oldest first. |
| `pull_request.create` | — | toolset | Opens a pull request from a branch the team pushed, through the instance's GitHub App, and records it as owned by the run's issue, which moves to In review. |
| `pull_request.get` | GET /v1/issues/{issue}/pull-request | all | Returns a pull request the issue owns as GitHub has it now: its state, draft flag, mergeable state, head and base, body, labels, requested reviewers, and each reviewer's latest decision. |
| `rule.archive` | POST /v1/rules/{rule_id}/archive | all | Archives a rule: it reaches no agent from the next compilation, and its versions stay. |
| `rule.get` | GET /v1/rules/{rule_id} | all | Returns a rule with its current version, or with the version asked for. |
| `rule.list` | GET /v1/rules | all | Lists the rules the caller can see with their current versions, newest first, optionally of one kind, owner type, project, team, or member, without the archived ones unless asked. |
| `rule.rollback` | POST /v1/rules/{rule_id}/rollback | all | Adds a new version with the content of an earlier one (CTX-14); nothing is rewritten, and an archived rule comes back. |
| `rule.upsert` | POST /v1/rules | all | Creates a rule, or adds the next version of the rule with the same owner and key; an archived rule comes back. |
| `run.force_end` | POST /v1/runs/{run_id}/force_end | api, mcp, cli | Ends a run at once, whether or not its worker can be reached: the current attempt is marked lost and fenced, so nothing its worker sends later is accepted; the run ends as stopped with outcome_detail forced; the team and the issue are free; the issue's checkout on the worker is released; and the issue is held as run.stop holds it. |
| `run.get` | GET /v1/runs/{run_id} | all | Returns one run: its issue and team, where it is (queued, starting, running, ending, ended), why a queued run has not started, and, once it ended, its outcome (finished, waiting, needs_you, failed, stopped) with the note and the detail. |
| `run.list` | GET /v1/runs | all | Lists runs newest first, on one issue, of one team, or both, each with its state and, once ended, its outcome and note. |
| `run.report` | — | toolset | Declares the outcome of this run (finished, waiting, needs_you, or failed) with an optional one-line note shown on the issue and the team, then end the turn: the run ends when the turn does. |
| `run.stop` | POST /v1/runs/{run_id}/stop | api, mcp, cli | Stops a run and holds its issue: the worker is told to cancel, the run ends as stopped, and the issue starts no run until a person releases the hold with hold.release. |
| `team.get` | GET /v1/teams/{team_id} | all | Returns one team the caller can see, with its grants and its roster. |
| `team.list` | GET /v1/teams | all | Lists the teams of the current organization that the caller can see, newest first, optionally of one project or reporting to one team, without the archived ones unless asked. |
| `team.queue` | GET /v1/teams/{team_id}/queue | all | Returns what a team will do next and why: its active run, the holds that stop it, and the issues waiting for it in the order it takes them, by priority and then by how long their oldest trigger has waited. |
| `team.waits` | GET /v1/teams/{team_id}/waits | all | Lists the waits of every issue assigned to a team that the caller may see, open ones first, each with its issue's key: what the team's waiting issues wait for, in one call. |
| `template.export` | GET /v1/templates/{template}/export | all | Returns a template file: one JSON document with the version, every template version its tree reaches, and the rules they carry. |
| `template.get` | GET /v1/templates/{template} | all | Returns a team template with one version's content: the team it describes and its child entries, each with the newest version of the child template. |
| `template.import_preview` | POST /v1/template-imports/preview | all | Checks a template file and shows what importing it would do, without storing anything: the resolved tree with each child entry's count range and project, each team's harness, agents and models, repository access, pool, and grants as the file states them, every version it adds or skips, every conflict, and every default Gremlet would apply for a field the file leaves out. |
| `template.instantiate_preview` | POST /v1/templates/{template}/instantiate-preview | all | Shows what instantiating a template version would create, without creating anything: every standing team of its subtree with its reporting line, project, harness, agents and models, worker or pool, grants, and repository access, any project a version declares, and every default Gremlet would apply for a field the templates leave out. |
| `template.list` | GET /v1/templates | all | Lists the organization's team templates by slug and then the built-in ones, each with its versions and the active teams instantiated from each version. |
| `wait.cancel` | — | toolset | Cancels an open wait of this run's issue, without waking it, and returns the wait. |
| `wait.command` | — | toolset | Registers a wait on a background command started with command_start_background and returns it. |
| `wait.list` | GET /v1/issues/{issue}/waits | all | Lists an issue's waits: timers, other issues, answers, approvals, reviews, and background commands. |
| `wait.timer` | — | toolset | Registers a timer on the issue of this run and returns the wait. |
| `worker_repository.list` | GET /v1/projects/{project_id}/worker-repositories | all | Lists, per worker, the project's repositories it holds a copy of, with the copy's size, its fetch shape, when it was last fetched, and how long the first fetch took. |
| `workspace_policy.get` | GET /v1/projects/{project_id}/workspace-policy | all | Returns how the project's repositories reach workers: the project's own policy, the overrides for workers and teams, and the policy that applies where no override does. |
| `workspace_policy.resolve` | GET /v1/projects/{project_id}/workspace-policy/resolved | all | Returns the workspace policy that applies to a team of the project on a worker, each value with the scope it comes from: the team, the worker, the project, or the default. |

### projects.manage

| Operation | Route | Surfaces | What it does |
| - | - | - | - |
| `native_instructions.set` | POST /v1/projects/{project_id}/native-instructions | all | Sets who receives the instruction files a project's repository holds for harnesses (AGENTS.md, CLAUDE.md, and the like). |
| `project.archive` | POST /v1/projects/{project_id}/archive | all | Archives a project: it leaves the lists but its key stays reserved. |
| `project.create` | POST /v1/projects | all | Creates a project in the current organization, optionally with a repository, and returns it. |
| `project.update` | POST /v1/projects/{project_id}/update | all | Changes a project's name, key, instructions, default pool, visibility, or settings and returns it. |
| `project_intake.set` | POST /v1/projects/{project_id}/intake | all | Replaces a project's intake team and its ordered routing rules and returns them. |
| `project_repository.add` | POST /v1/projects/{project_id}/repositories | all | Attaches a repository to a project and returns it. |
| `project_repository.remove` | POST /v1/repositories/{repository_id}/remove | all | Detaches a repository from its project and returns it. |
| `workspace_policy.clear` | POST /v1/projects/{project_id}/workspace-policy/clear | all | Removes the override for a team or a worker, or without either the project's own policy, and returns what was removed. |
| `workspace_policy.set` | POST /v1/projects/{project_id}/workspace-policy | all | Sets the project's workspace policy, or with team_id or worker_id an override for that team or worker, replacing what that scope had. |

### teams.manage

| Operation | Route | Surfaces | What it does |
| - | - | - | - |
| `agent.add` | POST /v1/teams/{team_id}/agents | all | Adds a subagent to a team's roster and returns it. |
| `agent.archive` | POST /v1/agents/{agent_id}/archive | all | Archives a subagent: it leaves the roster at the team's next run and its history stays. |
| `agent.update` | POST /v1/agents/{agent_id}/update | all | Changes an agent's name, role, instructions, model, effort, tools, repository access, or position and returns it. |
| `gate_policy.list` | GET /v1/gate_policies | api, mcp, cli | Lists the gate settings of the organization, its projects, and its teams. |
| `harness.list` | GET /v1/harnesses | all | Reports, for every harness the platform drives, whether a team may set the size at which it compacts its conversation: the fact the platform decides per harness and a settings screen has to branch on. |
| `memory.restore` | POST /v1/memory/{key}/restore | api, mcp, cli | Adds a new version of a team's memory entry with the content of an earlier one, its pin included; nothing is rewritten, and a deleted entry comes back. |
| `model.catalogue` | GET /v1/harnesses/{harness}/models | all | Reports how a model is written for the harness, the providers the organization's key can serve for it, and which parts of a model Gremlet checks: the provider, never the model or the effort, because a credential does not publish the models it can run. |
| `team.archive` | POST /v1/teams/{team_id}/archive | all | Archives a team and its agents for good: it leaves the lists and takes no new work, and its history stays. |
| `team.create` | POST /v1/teams | all | Creates a team with its lead in a project and returns it with its roster. |
| `team.credential` | GET /v1/teams/{team_id}/credential | all | Returns the credential the team's next run would use on the worker it would land on, and whether that credential is at its limit: a worker's own login or the organization's key for the team's harness, by kind, provider, and id, never the secret itself. |
| `team.move` | POST /v1/teams/{team_id}/move | all | Moves a team, with everything under it, to report to another team in any project or to a member, and returns it. |
| `team.update` | POST /v1/teams/{team_id}/update | all | Changes a team's name, purpose, harness, disciplines, instructions, repository access, target, responsible member, visibility, settings, or grants and returns it with its roster. |
| `template.archive` | POST /v1/templates/{template}/archive | api, mcp, cli | Archives a template: it leaves the list and is not instantiated, while the teams made from it and the templates that point at its versions keep working. |
| `template.create` | POST /v1/templates | api, mcp, cli | Creates a team template with its first version and returns it. |
| `template.import_apply` | POST /v1/template-imports | api, mcp, cli | Stores the versions of a template file exactly as its preview showed them: a new template is imported, and a template the organization has gets the versions it lacks. |
| `template.instantiate` | POST /v1/templates/{template}/instantiate | api, mcp, cli | Creates the teams of a template version's subtree exactly as its preview showed them: the root team where it is placed, and under it the standing minimum of each child entry, with their reporting lines, any projects the versions declare, and the rules the templates carry. |
| `template.publish` | POST /v1/templates/{template}/publish | api, mcp, cli | Publishes the next version of a template, child entries included, makes it the current one, and returns it. |
| `template.restore` | POST /v1/templates/{template}/restore | api, mcp, cli | Brings an archived template back into the list, where it can be instantiated again. |
| `template.save_team` | POST /v1/teams/{team_id}/save-as-template | api, mcp, cli | Saves a team as a new template, or as the next version of one of the organization's templates: its name, purpose, harness, disciplines, instructions, repository access, pool, grants, lead and roster, and the rules it owns. |

### staffing

| Operation | Route | Surfaces | What it does |
| - | - | - | - |
| `hire.draft` | POST /v1/hires | all | Drafts a request to hire a child entry of the managing team's template, for an issue, with the budgets to carve for the new team. |
| `hire.get` | GET /v1/hires/{hire_request_id} | all | Reads a hire request: its state, budgets, and, once submitted, its preview or why it was refused. |
| `hire.list` | GET /v1/hires | all | Lists hire requests, the newest first: a managing team's, or every one the caller can see. |
| `hire.submit` | POST /v1/hires/{hire_request_id}/submit | all | Submits a draft, or a request whose capacity ask was answered, and runs the hiring checks in order. |
| `hire.update` | POST /v1/hires/{hire_request_id}/update | all | Changes a draft's budgets or issue. |
| `hire.withdraw` | POST /v1/hires/{hire_request_id}/withdraw | all | Withdraws a draft or a request still waiting for a person; a decided one stays as it is. |
| `hiring_policy.effective` | GET /v1/teams/{team_id}/hiring-policy | all | Resolves the hiring limits that bind a managing team: for each, the strictest value any policy above the team sets and where it is set, with the counts a hire is checked against. |
| `team.dismiss` | POST /v1/teams/{team_id}/dismiss | all | Dismisses a team hired on demand and every team below it: they are archived with their agents, and their carved budgets return to what they were carved from. |

### workers

| Operation | Route | Surfaces | What it does |
| - | - | - | - |
| `relocation.cancel` | POST /v1/relocations/{relocation_id}/cancel | api, mcp, cli | Cancels a move that has not begun its cut-over: one waiting for a credential on the target, or fetching there. |
| `relocation.get` | GET /v1/relocations/{relocation_id} | api, mcp, cli | Returns a move: where it is (waiting for a credential, fetching on the target, cutting over, done, failed, or cancelled), what it waits for or why it failed, what the platform's copies lack when a worker was away, and each issue's checkpoint, its stopped run, when the target restored it, and whether its source still holds a copy. |
| `relocation.list` | GET /v1/relocations | api, mcp, cli | Lists the moves of a team, or the moves that took an issue (its own and its team's), newest first. |
| `relocation.preflight` | POST /v1/relocations/preflight | api, mcp, cli | Says what moving a team (every open issue of it) or one issue to a worker or a pool would do now, and every cause that keeps it from going ahead, each with the action that clears it: the target lacks a credential for the team's harness, does not offer the harness, is away, or is not a worker the placement rules let the team use; a checkout is in the middle of a merge or rebase; the checkout on the source is shared with work that does not move. |
| `relocation.start` | POST /v1/relocations | api, mcp, cli | Moves a team (every open issue of it, and its later runs) or one issue to a worker or a pool. |
| `worker.list` | GET /v1/workers | all | Lists the workers of the current organization, newest first, with whether each is online and when it was last heard from, the harness versions it offers, and how many attempts it runs at once. |
| `worker_pool.list` | GET /v1/worker-pools | all | Lists the pools of the current organization that have settings, by name: whether each is replaceable and its grace period. |
| `worker_repository.prefetch` | POST /v1/projects/{project_id}/worker-repositories/prefetch | all | Asks a worker to fetch the project's repositories into its copies, without making a workspace, so that an issue moved there does not wait for a clone. |

### pull_requests

| Operation | Route | Surfaces | What it does |
| - | - | - | - |
| `pull_request.check_log` | — | toolset | Returns the end of the log of a GitHub Actions job that ran on a pull request of the run's issue, by the job_id pull_request_checks gave: 64 KiB by default, at most 1 MiB. |
| `pull_request.checks` | GET /v1/issues/{issue}/pull-request/checks | all | Returns the check runs and commit statuses of the pull request's head commit with one verdict (failing, pending, passing, or none) and the failing checks listed apart. |
| `pull_request.comment_create` | — | toolset | Writes a comment in the conversation of a pull request the run's issue owns, or, with reply_to, an answer in the review thread of a comment on the diff. |
| `pull_request.comment_list` | — | toolset | Returns the timeline of a pull request of the run's issue, oldest first: conversation comments, comments on lines of the diff, and reviews, with the review threads and whether each is resolved. |
| `pull_request.merge` | — | toolset | Merges a pull request the run's issue owns, if its head is still the commit given or last seen. |
| `pull_request.thread_resolve` | — | toolset | Marks a review thread of a pull request the run's issue owns as resolved, or reopens it with resolved false. |
| `pull_request.update` | — | toolset | Changes a pull request the run's issue owns: its title, body, base, whether it is open or closed, whether it is a draft, its labels, and the reviewers asked for. |
## What only a run can call

Sixteen operations exist only inside a run, with no REST route, because only a run makes them: the asks it places and withdraws (`ask.question`, `ask.approval`, `ask.secret`, `ask.manual_step`, `ask.withdraw`), the waits it registers and cancels (`wait.timer`, `wait.command`, `wait.cancel`), the outcome it reports (`run.report`), and the pull request its branch became (`pull_request.create`, `pull_request.update`, `pull_request.comment_create`, `pull_request.comment_list`, `pull_request.thread_resolve`, `pull_request.merge`, `pull_request.check_log`).

They are the operation of the toolset's injected half: an agent gets them through the shim in its workspace, and nobody else can call them, which is what makes a run's outcome, its asks and its pull request its own. A person reads what a run made of them over REST — `ask.list`, `ask.get`, `approval.list`, `approval.get`, `pull_request.get`, `pull_request.checks`, `run.get` — and decides them there.

## The person-only operations

Eighty-nine operations have no toolset entry at all, because a run's agent must not decide them for itself. A personal access token may call some of them, within its scopes and the member's role; the rest refuse a token with `session_required` because only a signed-in person does that thing.

| Group | Operations | What a person does |
| - | - | - |
| Setup and sign-in | `setup.get`, `setup.complete`, `session.create`, `session.get`, `session.delete`, `device_request.lookup`, `device_request.approve`, `device_request.deny`, `oauth_request.get`, `oauth_request.approve`, `oauth_request.deny`, `oauth_authorization.list`, `oauth_authorization.revoke`, `api_token.create`, `api_token.list`, `api_token.revoke`, `api_token.scopes`, `enrollment_token.create`, `enrollment_token.list`, `enrollment_token.revoke` | Creates the first administrator, signs in and out, approves or denies a CLI's device code and an external client's OAuth request, revokes a sign-in, makes and revokes personal access and enrollment tokens. |
| People | `member.list`, `member.update`, `member.deactivate`, `member.reactivate`, `member.password_reset`, `member.revoke_credentials`, `member.responsibilities`, `invitation.create`, `invitation.list`, `invitation.preview`, `invitation.accept`, `invitation.revoke`, `access_grant.add`, `access_grant.list`, `access_grant.remove` | Changes a member's role, deactivates and reactivates them, makes a password reset link, cuts their credentials, makes and revokes invitation links, sees who has access and gives or removes it. |
| The organization's settings | `organization.settings.update`, `organization_key.set`, `organization_key.list`, `organization_key.delete`, `secret.set`, `secret.list`, `secret.delete`, `budget.set`, `budget.list`, `budget.archive`, `model_price.set`, `model_price.list`, `gate_policy.set`, `hiring_policy.set`, `hiring_policy.list` | Changes the organization's settings, its keys per harness and provider, its secrets, budgets, model prices, approval gates and hiring limits. |
| Projects and teams | `template.create`, `template.publish`, `template.instantiate`, `template.save_team`, `template.import_apply`, `template.archive`, `template.restore`, `team.keep` | Makes, publishes, instantiates, imports, archives and restores templates, and keeps a team hired on demand so it leaves the queue for good. A run's toolset reads templates (`template.list`, `template.get`, `template.export`, and the two previews) and never changes them. |
| Runs and their work | `run.stop`, `run.force_end`, `approval.decide`, `ask.answer`, `comment.update`, `comment.cancel`, `deliverable.review`, `issue.move`, `issue.mark_read`, `issue.changes`, `issue.change.diff`, `issue.change.document`, `issue.discard_leftover`, `issue.take_leftover` | Stops a run or ends it without its worker, decides an approval, answers an ask, edits or withdraws a pending comment, reviews a deliverable, moves an issue and the issue's work between projects, marks it read, reads the changes a run made, discards or takes a leftover checkpoint. |
| Where work runs | `worker_pairing.lookup`, `worker_pairing.confirm`, `worker_login.list`, `worker_login.notice`, `worker_login.sign_in`, `worker_login.choose`, `worker_login.acknowledge`, `worker_login.sign_out`, `worker.remove`, `worker_pool.set`, `relocation.preflight`, `relocation.start`, `relocation.get`, `relocation.list`, `relocation.cancel` | Confirms a pairing code, signs a worker into a harness and chooses which login it uses, removes a worker, sets a pool, and moves a team or an issue to another worker. |
| The Drives and memory | `drive.restore`, `memory.restore` | Restores an earlier version of a Drive file or a memory entry; nothing is ever rewritten. |
| Inbox and the phone | `notification.list`, `notification.count`, `notification.read`, `notification.read_all`, `notification_rules.get`, `notification_rules.update`, `push.public_key`, `push_subscription.create`, `push_subscription.list`, `push_subscription.delete` | Reads and marks the inbox, sets which events reach it and the phone, and registers or removes a phone. |
| GitHub | `github_app.create`, `github_app.get`, `github_installation.connect`, `github_installation.list`, `github_installation.repositories` | Creates the instance's GitHub App, installs it, and picks the repositories it reaches. |
| Usage, terminals and the stream | `usage.summary`, `workspace_terminal.open`, `workspace_terminal.attach`, `workspace_terminal.list`, `workspace_terminal.close`, `stream.open` | Reads what runs used, opens, attaches to, lists and closes a workspace terminal, and keeps the SSE stream open. |

Three of these are the ones a script most often reaches for and cannot have: creating an invitation, setting a budget, and reviewing a deliverable. Each ends in a `session_required` for a token, by design — a token that could invite a person or raise a budget is a token that can widen its own access.

## The capability map

One list of what a person can do, each capability with a stable id, where they do it in the interface, what a run's agent calls through the toolset, and what a script, an external MCP client, the CLI, or a test calls instead. The CLI spells an operation as `<group> <action>`, so `issue.create` is `gremlet issue create` and `relocation.start` is `gremlet relocation start`; `--json` gives the result on stdout, `--input` takes the whole body as JSON on stdin, and `docs/cli.md` has the rest.

| id | What a person can do | In the interface | Through the toolset | Through the CLI or REST |
| - | - | - | - | - |
| `issues` | Create an issue, give it a goal and a description, assign it to a team or a member, comment on it, attach a file, change its status, priority, labels, due date or parent, relate it to another issue, move it to another project. | New issue, the issue list, the issue page | `issue.create`, `issue.get`, `issue.list`, `issue.update`, `issue.assign`, `comment.add`, `comment.list`, `attachment.add`, `attachment.list`, `attachment.read`, `issue_relation.add`, `issue_relation.remove`, `label.list` | `gremlet issue …`, `/v1/issues` |
| `runs` | Watch a run, read its transcript across runs and agents, steer it, interrupt it, queue a message for after it, stop it, end it without its worker, resume what was held. | The issue page's status and transcript, the inbox | `issue.transcript`, `issue.session`, `run.report` (the run's own), `wait.timer`, `wait.command`, `wait.cancel` (the run's own) | `gremlet issue transcript`, `gremlet run get`, `gremlet run stop`, `gremlet run force-end`, `/v1/runs` |
| `asks` | Answer a team's question, hand it a secret, do the step only a person can do, approve or refuse one exact call with its arguments. | The inbox, the issue page | `ask.question`, `ask.secret`, `ask.manual_step`, `ask.approval`, `ask.withdraw` (all the run's own) | `gremlet ask list`, `gremlet ask answer`, `gremlet approval decide`, `/v1/asks`, `/v1/approvals` |
| `deliverables` | Read what a run submitted, look at a document's text and the text it replaces, approve it or ask for changes, withdraw it. | The issue page, the pull request view | `deliverable.submit`, `deliverable.get`, `deliverable.list`, `deliverable.withdraw` | `gremlet deliverable review`, `/v1/issues/{issue}/deliverables` |
| `pull_requests` | Open a pull request from a run's branch, read its checks and their logs, comment in its conversation or on a line of the diff, resolve a review thread, merge it. | The pull request view, the issue page | `pull_request.create`, `pull_request.update`, `pull_request.comment_create`, `pull_request.comment_list`, `pull_request.thread_resolve`, `pull_request.merge`, `pull_request.check_log` (all the run's own) | `gremlet pull-request get`, `gremlet pull-request checks`, `gremlet pull-request merge`, `/v1/issues/{issue}/pull-request` |
| `context` | Write the rules that say how work is done, address them to a person, a team, a project or everyone, set their load mode, see what each agent would be told and why, keep and restore team memory, bring back an earlier version of a rule. | Settings → Rules, the team page's Context views and memory | `rule.upsert`, `rule.get`, `rule.list`, `rule.archive`, `rule.rollback`, `memory.write`, `memory.get`, `memory.list`, `memory.delete`, `context.effective` | `gremlet rule …`, `gremlet memory …`, `gremlet context effective`, `/v1/rules`, `/v1/memory`, `/v1/context/effective` |
| `projects` | Create a project with a repository and a key prefix, attach and detach repositories, set the intake team and its routing rules, set the workspace policy and its overrides, give access to a private project, archive it. | Projects, the project page with its workspace policy | `project.get`, `project.list`, `project_repository.list`, `project_intake.get`, `workspace_policy.get`, `workspace_policy.resolve` | `gremlet project …`, `gremlet workspace-policy …`, `/v1/projects` |
| `teams` | Create a team from a template or by hand, edit its name, purpose, harness, disciplines, instructions, repository access, target and responsible member, add and change the agents of its roster, move it, keep it, dismiss it, archive it, save it as a template, publish and instantiate templates. | Teams, the team page, Settings → Team templates | `team.get`, `team.list`, `team.create`, `team.update`, `team.archive`, `team.move`, `team.queue`, `team.waits`, `team.credential`, `agent.add`, `agent.update`, `agent.archive`, `agent.get`, `agent.list`, `template.list`, `template.get`, `template.export`, `template.instantiate_preview`, `template.import_preview` | `gremlet team …`, `gremlet agent …`, `gremlet template …`, `/v1/teams` |
| `staffing` | Set the hiring limits, read what binds a managing team, draft a hire with the budgets to carve, submit it, withdraw it, read its preview or its refusal. | The team page's hiring controls, Settings → Hiring policy | `hire.draft`, `hire.get`, `hire.list`, `hire.submit`, `hire.update`, `hire.withdraw`, `hiring_policy.effective`, `team.dismiss` | `gremlet hire …`, `/v1/hires` |
| `workers` | Add a worker, confirm its pairing code, see it online and its capacity, sign its harnesses in, choose which login Gremlet uses, read the provider's notice and acknowledge it, set a pool, fetch a project's repositories onto it, remove it. | Workers, Add worker, the worker page, This computer, Settings → API keys, Settings → Security | `worker.list`, `worker_pool.list`, `worker_repository.list`, `worker_repository.prefetch` | `gremlet worker list`, `gremlet worker_pool list`, `gremlet worker-pairing lookup`, `/v1/workers`, `/v1/workers/logins` |
| `relocation` | Move a team's work, or one issue's, to another worker or pool: see what a move would do now and every reason it cannot, start it, watch it, cancel one that has not cut over. | The team page's move, the worker page | — (a run moves nothing) | `gremlet relocation preflight`, `gremlet relocation start`, `gremlet relocation get`, `gremlet relocation cancel`, `/v1/relocations` |
| `terminals` | Open a terminal in a team's workspace, attach to it, list the open ones, close one. | The workspace view | — (a run's agent has its own shell) | `gremlet workspace-terminal open`, `/v1/workspace-terminals` |
| `drive` | List and read the files of a Drive, read any version, write, delete, read the history, read the bytes a Drive keeps. | Drive | `drive.list`, `drive.read`, `drive.write`, `drive.delete`, `drive.history`, `drive.usage` | `gremlet drive …`, `/v1/drive` |
| `settings` | Set the organization's keys, secrets, budgets, model prices, approval gates and hiring limits; read the model catalogue and the price table; make personal access tokens; connect GitHub. | Settings → API keys, Secrets, Run guards, Approvals, Tokens, GitHub; the Usage page | `harness.list`, `model.catalogue`, `gate_policy.list`, `drive.usage` (each read-only) | `gremlet organization-key …`, `gremlet secret …`, `gremlet budget …`, `gremlet model-price …`, `gremlet usage summary`, `/v1/organization/keys`, `/v1/budgets` |
| `inbox` | Read what needs a person, mark it read, mark everything read, count what waits, set which events reach the inbox and the phone, register a phone for push. | Inbox, Settings → Notifications | — | `gremlet notification …`, `gremlet push-subscription …`, `/v1/notifications` |

The map is what MCP-13 asks for and what a test asserts capability by capability: every boxed capability has a stable id, a place in the interface, a toolset entry or an explicit `—` where a run's agent must not act, and a CLI or REST path. When an operation is added to the registry, this table and `api/tools.json` are what say where it belongs.

## Where to go next

- [Your first hour in Gremlet](getting-started.md): the same operations in the order a new installation meets them.
- [The command line](cli.md): sign-in, the issue commands, the worker commands, and what a token may do.
- [Limits](limits.md): the budgets, guards, holds and rate limits behind the `rate_limited` and `try_again` answers.
- [Architecture](architecture.md) sections 4 and 5: the protocol the API is one surface of, and the operation registry it generates.
