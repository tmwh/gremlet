# Harnesses: what each one does, and what a login is

Gremlet has no model of its own. Every agent is a real agent CLI — a **harness** — running on a worker under a credential you can see and choose. That is the whole design: the harness decides how a turn is driven, what tools it can offer, and what models exist; Gremlet decides where it runs, what it is told, and who pays.

M1 drives three harnesses: **Claude Code**, **Codex CLI** and **oh-my-pi**. A fourth path exists in the architecture and not in the product, and this page says so plainly at the end.

## What each one is, in Gremlet's terms

| Harness | Written as | It is | Its provider |
| - | - | - | - |
| Claude Code | `claude_code` | Anthropic's own agent CLI, driven headless | `anthropic` |
| Codex CLI | `codex` | OpenAI's own agent CLI, driven over its app protocol | `openai-codex` |
| oh-my-pi | `oh_my_pi` | An open agent CLI that speaks several providers' subscriptions | None of its own — each sign-in names a provider |

A team has exactly one harness, and every run of that team is that harness. What differs between them is what Gremlet can offer the run and what a person has to know:

- **Subagents.** Claude Code and Codex CLI report their subagents' events live and attributed; oh-my-pi reports them after it subscribes. A team's roster becomes the harness's own subagent definitions either way, but how much of a subagent's work shows in the transcript depends on the harness.
- **Subagent tools.** Claude Code takes allow and deny lists and its own MCP servers per subagent; Codex CLI offers feature groups only; oh-my-pi gives a subagent its built-in tools and no MCP tools.
- **The compaction threshold.** For a harness that lets a team set the size at which it compacts its conversation, the team's settings offer it; for one that does not, the harness keeps its own threshold and no control appears. `GET /v1/harnesses` reports which harnesses allow it.
- **Instruction files.** Each harness reads its own instruction files from the repository natively — `AGENTS.md`, `CLAUDE.md` and the rest — and `native_instructions.set` decides which teams receive them. Rules written on the platform are delivered beside them, in the harness's own way.

Nothing above is a preference you must set twice: choose the harness for what the team's work needs, and Gremlet tells each team the same things through whichever door its harness has.

## Models: the name carries the provider

An agent's model is written `<provider>/<model>`, such as `anthropic/claude-…` or `openai-codex/…`. The part before the slash is the **provider**, and it is the part that decides where the money and the permission come from: a provider is what a login is a login to, and what the organization's key is a key for.

The model catalogue reports, per harness, how a model is written for it, which providers the organization's key can serve, and what Gremlet checks. It checks the **provider and nothing else** — not the model's name, not the effort — because a credential does not publish the models it can run. What the name does not say is caught at launch: a run whose harness reports it is running a different model is stopped rather than left to spend. Choosing a model is therefore two decisions: the provider, which Gremlet can enforce, and the model and effort, which the harness answers for.

## What a login is, and where it lives

A **login** is a sign-in the harness itself made on a worker. It lives where that harness keeps its own credentials for the worker's operating-system user — the standard place the CLI uses, usable by a person outside Gremlet. Gremlet never signs anyone in or out of a harness, never reads or copies the credential, and never moves it: the worker's page signs a harness in by running the CLI's own sign-in on that machine, in a terminal the web app shows, and afterwards Gremlet only knows that a login for that harness and provider exists, and which one is **in use**.

Three facts follow from that, and they are the ones people get wrong:

- A login belongs to **one worker**. Signing a harness in on a laptop does not sign it in on a server.
- A harness may hold **several** logins, one per provider. oh-my-pi does by design: its three providers are three logins, and "Use this login" picks the one Gremlet uses. A run waiting on a subscription limit is never moved to another login of the same provider — a limited plan means the work waits, not that it borrows a different one.
- A login is **not** something Gremlet can hand to a container. oh-my-pi's cannot serve a run inside a container at all, because its credential is a SQLite database in write-ahead mode; a container run of oh-my-pi needs the organization's key instead.

The **organization's key** is the other half: one key per harness and provider for the whole organization, set under Settings → API keys by an owner or admin, encrypted under the master key, and never shown again after it is saved. It pays when no login can serve a run, and it is what an unattended setup uses on purpose — an API key bills to the organization rather than to somebody's subscription.

oh-my-pi is no provider's official client, and its subscription logins are used at the member's own risk: the worker's page asks the person to read a notice that names the risk per provider before the login can be used, and records that acknowledgement. Claude Code and Codex CLI are their providers' own clients, and a person signs them in exactly as they would on their own machine.

## When the harness cannot take the model

A run never starts on a model nothing can pay for. When it cannot, the issue waits and says which of these it is, in the words of the cause the scheduler blocked it with:

| What the issue says | What it means, and what clears it |
| - | - |
| The provider of the team's model takes only a worker's login, and no worker the run may use has one | The provider does not accept a key at all. Sign a worker in for it. |
| No worker the run may use has a login that can serve it, and the organization has no key | No login for that harness and provider on a worker the team may use, and no key either. Do one of the two. |
| A model of this team is of another provider than the worker's login | The worker holds a login, but for a different provider from the model's. **Change provider** jumps to the worker page's logins. |
| oh-my-pi cannot use the worker's login in a container | The team runs in a container on a shared worker. Add the organization's key for oh-my-pi, or run it on a personal worker. |
| Every credential that could pay for the run is at its limit | Not a configuration problem: the subscription or key is spent, and the issue shows when the limit resets. |

Each of these is a wait rather than a failure, and each is visible before the work is lost — an issue that waits keeps its place and its context. `docs/api.md` lists the reasons the scheduler reports with them, and [Limits](limits.md) says what a subscription at its limit does.

## The fourth path

The architecture describes a **generic ACP adapter** — any agent that speaks the Agent Client Protocol, not only the three above — and it is P1, not M1: the adapter contract is written to take it, `docs/research/harness-acp.md` assesses what one such implementation does and does not offer, and no team in M1 can choose it. Read that document as the plan, not as a harness you can select.
