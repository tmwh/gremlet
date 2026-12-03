# Rules, context and team memory

A team is told what it needs before each run, and nothing else: the rules that apply to it, compiled per run and per agent, with each one's text delivered in the mode its owner chose. Nothing an agent is told is written into the conversation and lost — the same compiler builds the bundle for every run, and you can read what it would build without starting one.

Three things are worth keeping apart. A **rule** is one piece of standing instruction with a key, an owner, a version, a selector and a load mode. **Context** is what the compiler makes of every rule that applies, for one agent of one team. **Team memory** is what the team itself has learned, which the lead reads by index and opens when it needs.

## A rule

Every rule has six parts:

| Part | What it says |
| - | - |
| Key | The rule's stable name at its owner. Writing the key again adds a version; it never replaces one. |
| Owner | The organization, a project, a team, or one member. A member's own rules apply to the runs they are responsible for and to no one else's. |
| Version | Every write adds one, and versions are never overwritten. Rolling back is a new version with an earlier one's content; archiving keeps every version for a person to read and restore. |
| Content | The text an agent is given. |
| Selector | Which issues or paths it is for: labels, paths, or neither, checked against the load mode. |
| Load mode | How the text reaches the run. |

The four load modes decide how much of the run a rule occupies:

| Mode | What the agent gets |
| - | - |
| `always` | Its text is in the system text of every run of the team. The always text has a limit, and a rule that would take it past the limit is demoted to the index rather than truncated. |
| `index` | A one-line description in the index, and the text when the agent asks for it — the mode for a rule that matters sometimes. |
| `trigger` | Its text is delivered when the issue has a matching label or the files it touches match the rule's paths. A trigger needs labels or paths, and paths are refused in any other mode. |

A rule reaches a run from one of four sources, and the interface names which: written on the platform (Settings → Rules), the instructions of a project, a team or a roster agent (each compiled as one rule), the repository's own instruction file that the harness reads by itself — `AGENTS.md`, `CLAUDE.md`, and the others, with `native_instructions.set` deciding who receives them — and a rule file in the project's repository, `.gremlet/rules/<key>.md`, read from its default branch.

Who may write one follows the owner. An organization or project rule is written by owners and admins, a team's by that team's responsible member and admins, and a member's own by that member. A team's call is a **proposal**: it returns `approval_required`, and the change is written exactly as proposed once the issue's responsible member approves it, which is how a team sharpens its own instructions without being able to widen them.

## Context

Before each run the compiler walks the rules in owner order — organization, then project, then team, then member — and narrower rules replace broader ones of the same key. Each agent gets its own bundle: the lead's, and a bundle for every agent on the roster, because a subagent's instructions and its own rules ride with it.

The team page's **Context views** show the result: every rule that applies, in delivery order, with its owner, its source, its version, its selector, its load mode, its size, and whether it replaced a broader rule or was demoted to the index because the always text was over its limit — and every rule that does not apply, with the reason. `GET /v1/context/effective` returns the same thing without starting a run, which is the fastest way to answer "why does this agent not know that" and the honest way to check a rule before you rely on it. Whoever can see the team can read it.

## Team memory

Memory is the team's own: an entry has a key, a one-line description, a body, and versions like a rule. The lead sees the index — keys and descriptions — and opens the entries it needs with `memory.get`, so a team remembers more than fits in its context.

A team writes its own memory through its lead, with no approval needed, and its write always leaves the entry **unpinned**: only a person pins an entry into the lead's standing context. A person who may edit a team's rules edits, deletes and restores its memory. Deleting archives an entry — it leaves the lead's index from the next run and its versions stay — and restoring adds a new version with an earlier one's content and its pin. A team keeps at most 200 entries of 8 KiB each.

Memory is what makes a team survive its own limits: it outlives compaction, because the working state of a run lives in the issue's plan and in the team's memory rather than in the conversation, and it travels when a team moves to another worker.
