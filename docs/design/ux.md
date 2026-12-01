# Gremlet UX design

| | |
| - | - |
| Status | Proposed. The interaction design is this document's. The look is a choice each person makes: Gremlet has many themes (the owner's decision of 2026-12-01, see [themes.md](themes.md)), and everything here is drawn in the default one. |
| Covers | Every P0 surface of PRD section 8.13 on web, desktop and phone, and the P1 pieces that shape the P0 layout. |
| Built on | PRD v1.3 (D1 to D56), architecture sections 4.2, 11, 12, 12.4, 12.5 and 20, and three decisions the owner made on 2026-12-01: a team belongs to one project; a managing team may hire teams by itself within limits a person sets; teams, and the templates they are hired from, form a tree (sections 3.1 and 6.4). |
| Prototype | [prototype/index.html](prototype/index.html): one self-contained file, open it in a browser. Built by `node docs/design/build.mjs` from [prototype/src](prototype/src). |
| For engineers | [handoff.md](handoff.md): token changes, missing components, build order for M1. |

This document says how Gremlet behaves in front of a person. Where it names a requirement (ISS-3, RUN-5) it means the row of that name in the PRD. Where it says "the prototype" it means the file above; every screen named here has a route in it, listed in section 5.

Nothing here changes the product, with one exception that is the owner's. On 2026-12-01 he decided that teams live inside projects and are hired from templates, that a managing team may hire teams by itself within limits, and that teams and templates are hierarchical. This document follows those decisions while the PRD is brought in line. Section 16 lists the places where the design needed something the PRD does not say, or says differently. Section 17 lists what the design had to assume where the three decisions are silent, and where each assumption stands now. Both are for the owner.

## 1. Design principles

1. **The issue is the conversation.** A person talks to a team in one place, and that place is the issue. Chat with a team, a comment on an issue, a steer to a running agent and an answer to a question are the same act with the same composer. There is no second inbox of "chats".
2. **Decisions come to the person; work does not.** The interface interrupts for a decision and for nothing else. Everything a person must do is one card with the facts needed to decide and the buttons to decide with. Everything else is something to look at when curious.
3. **Always say what is happening, in a sentence.** A status is never only a colour or an icon. Every working, waiting, stopped or failed thing carries one line that names the cause and the next event: "Waiting on a limit. Your Claude Max 5-hour window resets at 16:40." If the platform does not know, it says what it last knew and when.
4. **The work is collapsed, the result is not.** A run is hundreds of steps. The conversation shows what the team said and one line for what it did ("Worked for 6m, 31 steps"); the steps open in place. The deliverable, its checks and what it cost are always one glance away in the context pane.
5. **Nothing is lost, and the interface says so.** Runs survive a closed laptop, a dead worker and a hit limit. Whenever something stops, the same sentence that names the cause says what was kept ("The session and the workspace are saved").
6. **Risk is spelled out where it is taken.** An action that leaves the workspace or cannot be undone states its consequence on the button's own card, asks once more, and never has a keyboard shortcut that fires it blind. Reversible actions do not ask; they offer Undo for five seconds.
7. **One layout, three sizes.** Web, desktop and phone show the same objects with the same names in the same order. The phone drops panes, never capabilities; the desktop app adds what only a native program can do and removes nothing.
8. **Keyboard first, pointer complete.** Everything is reachable from the command palette and by shortcut, and everything is also a visible control. No feature exists only behind a key.
9. **Plain words; gremlins at the edges.** Working concepts keep plain names (PRD 7.1). The gremlin is the face of an agent, the voice of an empty state and nothing else.

## 2. Vocabulary

The interface uses the PRD's nouns and no others: organization, project, team, team lead, subagent, roster, issue, run, session, workspace, worker, pool, harness, account, rule, memory, budget, approval, deliverable. The clarifications the interface has to keep straight:

| Word | Means | Never called |
| - | - | - |
| Project | What the work is about and where it lives: a repository or a folder of documents, with its setup, secrets and rules. It is the container: teams are hired into a project and work only there. | Workspace, repo, space |
| Team | A lead and its subagents on one harness, in one project, working on one issue at a time. The thing a person talks to and gives work to. It reports to at most one other team. | Agent, bot, assistant |
| Template | A team without a project: a lead, a roster, the rules the team owns, its routines. Or a tree of them: a managing team with the kinds of team it has under it and how many of each. Belongs to the organization. Hiring copies it into a project. | Preset, blueprint |
| Managing team | A team with teams under it. It gives them work as issues and, when a person allows it, hires more of them. "Management" is the built-in one. | Orchestrator, supervisor |
| Staffing | What a managing team may hire by itself: a mode, and for each kind of team under it a range (how many always stand, and up to how many). Set by a person. | Scaling, autoscaling |
| On demand | The mark of a team that a managing team hired by itself. It is an ordinary team, and it is dismissed after a set time with no open issue. | Temporary, ephemeral |
| Theme | A named look that a person picks for themself: colours, type and the shape of corners. Nothing else differs between themes. | Skin, direction |
| Mode | Light or dark, or System to follow the device. Chosen apart from the theme; every theme has both. | Theme (for light and dark) |
| Gremlin | Any single agent: a lead or a subagent. Has a name, a role and a generated square pixel avatar. Used where one agent is meant ("Fizz is running tests"). | Used for a team |
| Run | One stretch of work by a team on an issue, from a trigger to an outcome. Numbered per issue ("Run 3"). | Session, job, task |
| Session | The harness's memory of an issue. Persists across runs. A person meets the word only when it matters: when it is saved, moved, or could not be resumed. | Conversation |
| Worker | A machine that runs teams. "mira-mbp", "atlas". Personal (one member's computer) or the organization's. | Device, node, runner |
| Account | A member's subscription or API key for a harness. Shown as "Mira · Claude Max". | Credential, connection |

People and gremlins are told apart at a glance by shape: **people are round** (initials or a photo), **gremlins are square** (pixel avatar). A team is shown by its lead's avatar.

## 3. Information architecture

### 3.1 Objects and where they live

```
Gremlet HQ (an organization)
├─ Inbox                    what needs me, what I wait on, what happened; across all projects
├─ Issues                   list and board across projects; filters by project, then by its teams
│   └─ Issue                the conversation, the live run, the context pane
├─ Organization             the chart: who reports to whom, from people down; the same teams by project
│   ├─ Project              Teams · Issues · Context · Settings
│   └─ Team                 Chat · Queue · Roster · Context · Settings
├─ Workers
│   └─ Worker               harnesses and accounts, load, what runs here
├─ Usage and budgets
└─ Settings                 You: appearance, notifications, accounts and limits
                            Organization: members, team templates, approvals, rules, git, security
```

Rules that keep this small:

- **An issue has one address** and opens the same view from the inbox, a list, a team's chat, a notification, a link in a comment or the palette. The team's Chat tab is that same view of the team's current issue with the team's queue beside it.
- **A team owns its people-facing configuration**: roster, rules, memory, budget, worker, responsible member. There is no separate "agents" surface.
- **A project is the container, and a team lives in exactly one.** A project holds what the work is about (a repository or a Drive folder, setup, secrets, rules, budget, the issue key prefix) and the teams hired to do it. A team takes only its project's issues and works in that project's workspaces.
- **Teams form a tree.** A team reports to at most one other team; a team with none above it reports to the member responsible for it. Work goes down the lines as issues, and what blocks a team goes back up. The tree is the primary map of the organization (6.4).
- **A team works in its parent's project unless it has its own.** Every team still has exactly one project. A managing team can therefore sit above teams that work in different projects, and a top team can live in a project with no repository. The chart marks a team that has a project of its own.
- **An issue is created in a project and keeps the project as its own field.** An issue can wait in the backlog with no team, or be assigned to a person, so its project cannot be read from its team. Only the teams of its project can be given it.
- **Templates carry a team across projects.** A team is never shared between projects. The same kind of team in a second project is a second team hired from the same template (ORG-1, ORG-2, TEAM-18), with its own queue, memory and budget. A template can be a tree, so a whole branch of the organization is hired in one step.
- **Workers, accounts and people belong to the organization**, not to a project: one laptop or one subscription serves teams of several projects.
- **Accounts and limits are personal**, so they live under "You" in Settings and are surfaced, read-only, wherever they affect work: the issue's context pane, the team card, the worker page, Usage.

### 3.2 Addresses

Every state a person might want to return to or send to someone has a URL. The prototype uses the same shape after `#`.

| Address | Opens |
| - | - |
| `/inbox`, `/inbox?tab=others` | Inbox, on a tab |
| `/issues`, `/issues?team=core&view=board` | Issues, filtered, as list or board |
| `/issue/GRM-142`, `/issue/GRM-142?pane=changes`, `…#event-<id>` | An issue, a pane of it, a moment in its conversation |
| `/org` | The organization chart |
| `/projects`, `/project/GRM`, `/project/GRM/issues`, `/project/GRM/context`, `/project/GRM/settings` | The same teams by project; a project and its tabs |
| `/team/core`, `/team/core/roster`, `/team/core/context` | A team and its tabs. The address does not contain the project, so a link to a team does not depend on a key prefix. |
| `/workers`, `/worker/atlas` | Workers |
| `/usage`, `/settings/accounts` | Usage; a settings section |

Issue keys are a project prefix and a number (GRM-142). The key is what people say, type in the palette, paste in commits and see in notifications. A dialog that represents a place in a flow (new issue, hire, pair, sign in) is addressable too, so a notification or the CLI can deep-link into it.

### 3.3 The shell on web and desktop (1024 px and wider)

Three regions, left to right:

| Region | Width | Holds |
| - | - | - |
| Sidebar | 248 px, collapsible to hidden with `⌘B` | Organization switcher, search, new issue. Inbox (with the count of what needs me), Issues, Organization (the chart). Then **Projects** as a tree. Each project is a row (repository or folder icon, name, open issues, a button that hires a team into it) that opens the project and can be folded. Under it are its **teams** in reporting order, a team indented under the team it reports to, each as a row: lead avatar, name, one status line, time of last change. A team hired on demand has a small bolt after its name. The heading opens the page of all projects and carries "Add a project". At the bottom: Workers (count online), Usage and budgets, Settings, me. |
| Main | fluid, content column capped at 820 px for conversation and 920 px for pages | A strip of open tabs, then the view: a 44 px header (title, status, primary action) and the body. |
| Context pane | 400 px, toggled with `⌘\` | Only on an issue. Overview, Session, Changes, Context. |

The sidebar's team rows are the product's heartbeat: without opening anything a person sees which teams work, which wait and on what, and which are stuck. The row's status line is the same sentence the issue shows above its composer, shortened.

**Tabs.** The strip above the view holds what the person has opened: issues, teams, pages. It is a browser's tab strip inside the app, so that following three issues at once does not need three windows. Tabs are per client, restored on launch, closed with `⌘W`, and an issue tab shows that issue's live status icon. Opening something from the sidebar reuses the current tab; `⌘`-click opens a new one. On the web the strip is optional (Settings → Appearance) because the browser already has tabs; in the desktop app it is on.

### 3.4 The shell on a phone (under 760 px)

- The sidebar becomes a bottom bar: **Inbox** (with the count), **Issues**, **Organization** (the chart as an outline, with a switch to the same teams by project), **Workers**, **More** (usage, notifications, accounts, settings, pause all).
- A view is one column. Lists push to detail; the header gets a back button.
- The context pane becomes a sheet from the header's pane button; on an issue that needs the person, the ask is in the conversation and pinned above the composer, so the sheet is never required to act.
- Tables become cards with labelled values. The tab strip is gone. Touch targets are at least 44 px; text inputs are 16 px so the browser does not zoom.
- Between 760 and 1024 px the sidebar is an overlay opened from the header and the context pane is a sheet.

## 4. Shared patterns

These recur on every screen. They are specified once here.

### 4.1 Status and attention

Status is **derived from what is happening**; nobody sets it by hand except to park or close work. Each status has one icon, one colour token and one word, and is always followed by its sentence.

| Status | Token | Said as | Example sentence |
| - | - | - | - |
| Working | `--status-working` | In progress | "Fizz is running tests" |
| Needs you | `--status-needs-you` | Needs you | "Approve the merge of gremlet#31 into master" |
| Waiting | `--status-waiting` | Waiting | "Waiting on GRM-142 and GRM-143", "Waiting on a limit · resets 14:20" |
| In review | `--status-review` | In review | "Waiting on review of gremlet#30" |
| Done | `--status-done` | Done | "Finished · gremlet#28 merged" |
| Failed | `--status-failed` | Blocked | "Run failed · harness exited with code 1" |
| Todo, Backlog, Paused, Stopped, Offline | `--status-idle` | by name | "Next in Core team's queue", "Paused by Tomás" |

The icons differ in shape as well as colour (a ring that spins, a diamond, a clock, a half disc, a filled check, a filled square with a cross, hollow circles), so status never depends on colour alone.

**"Needs you" is also a flag.** An issue that waits on CI can at the same moment hold an open question; a team that has moved on to its next issue can still have an ask outstanding on the previous one. So besides the issue status, *needs you* is shown as an amber diamond on anything that has an open ask for the viewer: the issue row, the team row, the tab, the app icon. The inbox count is the number of open asks addressed to me. The flag clears when the ask is answered or withdrawn.

### 4.2 The status line

Above every composer there is one line: status icon, status word, elapsed time or cause, and the one action that makes sense now.

| State | Line | Action |
| - | - | - |
| Working | "Working 4m 12s · Fizz is running `cargo nextest`" | Stop |
| Needs you | "Needs you · Approve the merge of gremlet#31 into master" | Show (scrolls to the ask) |
| Stopped | "Stopped by you · Held until you resume" | Resume |
| Worker offline | "Worker offline · mira-mbp has not answered since 14:03. The run continues if it comes back." | Move issue |
| Waiting on a limit | "Waiting on a limit · Your Claude Max 5-hour window resets at 16:40 (seen 14:06)." | Use an API key |
| Paused by budget | "Paused by budget · Core team used 20 of 20 hours of run time this week." | Raise the limit |
| Idle | nothing; the composer's hint says what sending will do | |

The same event is also written into the conversation as a system line with the full sentence, so the history reads correctly later.

### 4.3 The ask card

Every request to a person is one component with one anatomy, wherever it appears (in the conversation, in the inbox, in a notification, in the desktop tray):

1. **Who asks and what kind**: "Core team asks to merge", "Management asks", "Rivet proposes a rule change".
2. **The question as a title**, written as the decision: "Merge gremlet#31 into master".
3. **The issue** it belongs to, as a link.
4. **The facts needed to decide**, as two to four labelled lines: change size, checks, who reviewed; the draft's name and what changed; cost and what resumes.
5. **The answers as buttons.** The safe or expected answer is the primary button.

The kinds are fixed (ISS-9), so that every client draws the same seven cards:

| Kind | Buttons | Notes |
| - | - | - |
| Choice | up to four options, plus "Decide later" or a free answer | The options are the agent's; number keys choose. |
| Approval | Deny · Approve | For a gated action (GOV-3). If the action is irreversible, Approve turns into "Cancel · *the action in words*" ("Merge into master") and needs the second press. "Approve once" and "Save as rule" join the buttons with GOV-4 (P1). |
| Secret | a masked field · Save | States the scope, that the value is never shown again, and, until scrubbing ships, that a value a program prints enters the transcript (SEC-1). |
| Terminal step | Open the terminal · Done | For a sign-in or another command only a person may run; opens the restricted terminal of section 6.5. |
| Browser step | Open the page · Done | For a step that happens in the person's own browser. |
| Raise a budget | Raise · leave paused | Only a person with rights over that budget; a team never raises its own (GOV-2). |
| Limit run-out | Wait until 16:40 · Continue on the API key | Only the responsible member can answer (AGT-10). |

Three approvals carry a body of their own: a **deliverable to review** (Open draft · Approve; opening comes first), a **rule change** proposed by an agent (the diff of the rule text; Decline · Approve; a proposal never applies itself, CTX-13), and a **hire** (why, the limit it passes, the team that would be created, where it runs, who pays, its budget and what happens afterwards; 6.4).

Each button says what it will do, on the button or in the line under it. An ask names **who may answer it**. For everyone else the card is disabled with the reason ("Only Tomás can answer: it is his account") and a Nudge button, which mentions that person and creates no second ask.

### 4.4 Messages and receipts

Sending while a run is working offers three deliveries (RUN-5). The send button is labelled with the one in force and has a menu for the others:

| Delivery | Button | When the team reads it | Key |
| - | - | - | - |
| Steer | Steer | After the current step | `⏎` |
| Interrupt | Interrupt | Now; the current step is cut | `⌘⇧⏎` |
| Queue (P1) | Queue | When this run ends | from the menu |

When nothing is running the button says **Send** and the hint says what it starts ("Starts a run on this issue"). When a run cannot continue (limit, budget, offline) the hint says when the message will be read ("Rivet reads it when the run resumes at 16:40").

**Receipts and the pending strip** (RUN-5). A message that the team has not read yet is not in the conversation. It sits in a strip between the status line and the composer, one row per message: its text, how it will be delivered ("Steer · read after the current step", "Queued · read when this run ends"), and three controls: **Send now** (cut the current step and deliver it), **Edit** (pull it back into the box) and **Cancel**. When the team reads it, the row leaves the strip and the message enters the conversation at the point where it was read, with its receipt under it: "Steer · read after step 12", "Interrupt · step stopped, read at once". If Edit or Cancel arrives after the run has taken the message, the answer is "Too late: Rivet has already read this", not an error. A message that could not be sent at all (the person is offline) stays in the strip with Retry; nothing is ever silently dropped. The lead acknowledges a steer in its next message, which is the product's promise that it was heard.

A person can also write a **note for people**: a comment the team is not woken by. It is chosen from the first chip of the composer ("Core team" → "Note for people"), and the button then says "Add note".

### 4.5 Confirm, undo, and never by accident

| The action | Behaviour |
| - | - |
| Reversible (answer a question, approve a draft, pause a team, change a setting) | Happens at once. A toast offers Undo for 5 seconds. |
| Irreversible or outward (merge, publish, send, delete, pay) | The button changes into the action in words and must be pressed again; on a phone this is the "second tap". Nothing is ever confirmed by a swipe or a shortcut alone. |
| Wide (pause all teams, move a team, remove a worker) | A dialog that lists exactly what it touches ("Stops now: 1 run. Holds: 3 teams, 9 open issues. Until: you or another admin resumes") and names what is kept. |
| Raises a risk (subscription through an unofficial client, routing between subscriptions, a personal worker) | States the risk in the provider's or platform's terms, requires a tick, and is recorded (D28, D31, D33, D34). |

### 4.6 The states of any view

Every list and page has these states designed, not improvised:

| State | What it shows |
| - | - |
| Loading | Skeleton rows in the final layout, after 150 ms; never a spinner over a blank page. Cached data is shown at once and refreshed in place. |
| Empty | A gremlin (asleep), one sentence on what this place is for, and the one action that fills it. "Nothing needs you. The gremlins have it." |
| Error | What failed, in words; that nothing was lost; Try again; and a small technical line (status, request id, time) to quote in a bug report. |
| Offline (the person) | A banner: "You are offline. This is what Gremlet knew at 14:06. Teams keep working. What you write stays in the box until you are back." Views stay readable; actions that need the server are disabled with that reason. |
| Waiting | The status line of 4.2 with the cause and the next event. |
| Needs you | The ask card of 4.3, in place and in the inbox. |
| Stale | Any figure the platform only observes (a limit, a worker's load) carries when it was last seen: "62% of the 5-hour window · seen 14:05". |

## 5. Screen inventory

Every P0 surface, its layout, what it holds, its states, and its route in the prototype (after `prototype/index.html#`). "States" lists what is designed beyond the loaded state; the demo bar at the top of the prototype switches them.

| # | Screen | Layout | Holds | States | Requirements | Prototype route |
| - | - | - | - | - | - | - |
| 1 | **Inbox** | Tabs over a list of ask cards; on wide screens the selected item's issue opens beside the list | Needs you · Waiting on others · Updates | empty, loading, error, offline; confirm-on-second-press; undo | NTF-1, NTF-3, ISS-9, GOV-3 | `/inbox`, `?tab=others`, `?tab=updates` |
| 2 | **Issues: list** | Filter chips (projects; then the chosen project's teams), then rows grouped by status | Key, title, the status sentence, team, age | empty, loading, error, offline | ISS-1, ISS-2, ISS-8 | `/issues` |
| 3 | **Issues: board** | Columns by status, cards with key, title, sentence, team | Same data as the list | as the list | ISS-2 | `/issues?view=board` |
| 4 | **Issue** | Header; conversation; status line and composer; context pane | Section 6.1 | live, needs you, stopped, worker offline, waiting on a limit, paused by budget, session re-seeded | ISS-3, ISS-7, ISS-9, ISS-11, RUN-4, RUN-5, RUN-8, RUN-10, RUN-11 | `/issue/GRM-142`, `?run=…`, `?pane=…` |
| 5 | **New issue** | A small dialog (a sheet on a phone) | One text box, the project, one of its teams, priority, the key it will get, and where it will land in the team's queue | no team free, a project with no team | ISS-10, ISS-4, TEAM-7 | `?dialog=new-issue` |
| 6 | **Command palette** | Centered list under a search field | Go to, teams, issues, actions; creates an issue from typed text | no match | CLI-3, ISS-10 | `?dialog=palette` |
| 7 | **Organization: by project** | A section per project with its teams as cards, in reporting order | Project: name, key, repository, open issues, "Hire a team". Team card: lead, purpose, roster avatars, status sentence, harness, worker, who pays, budget bar | no projects; a project with no team | WEB-2, TEAM-1, TEAM-8, AGT-15 | `/projects`, `?scenario=empty` |
| 8 | **Team: chat** | Team header; left column of the team's issues (now, up next, waiting, done); the current issue's conversation and composer | Section 6.2 | working (steers), free (first message opens an issue), paused | TEAM-14 to TEAM-17 | `/team/core`, `/team/mgmt` |
| 9 | **Team: queue** | Now · Up next (ordered) · Not holding the team | The one active issue, the queue by priority then wait, issues waiting on something | empty queue | TEAM-7 | `/team/core/issues` |
| 10 | **Team: roster** | List of agents; editor for the selected one | Name, role and handle, what it does, disciplines, model and effort, tools; what the harness does not enforce | unsaved changes; add a subagent | TEAM-3, AGT-6, AGT-18, ORG-4 | `/team/core/roster` |
| 11 | **Team: context** | Sub-tabs: Effective context · Rules · Memory | Section 6.6 | a proposal waiting for approval; a newer version waiting for the next run | CTX-1 to CTX-17, TEAM-11 | `/team/core/context` |
| 12 | **Team: settings** | Stacked blocks | Its project; where it runs; who pays and who it answers to; budget; what it may do without asking; its template (hired from, save as a template, export); who it reports to. On a managing team, Staffing comes first (row 29) | | TEAM-6, TEAM-9, TEAM-10, GOV-1, GOV-10, ORG-2 | `/team/core/settings`, `/team/mgmt/settings` |
| 13 | **Hire** | Three-step dialog: Template · Setup · Review. The first step sets the project and who the team reports to, and shows what the chosen template hires | Section 6.4 | one team; a tree of teams; not signed in on the chosen worker | ORG-1, ORG-2, TEAM-18 | `?dialog=hire&arg=GRM` |
| 14 | **Pause a team / pause all** | Confirm dialogs that list what stops and what is kept | | | TEAM-9, GOV-9, RUN-11 | `?dialog=pause`, `?dialog=stop-all` |
| 15 | **Move a team** | Preflight dialog, then progress | Section 6.4 | blocked by a missing sign-in; session cannot be resumed | TEAM-10, WRK-12, D30, D32 | `/team/web/settings?dialog=move&arg=web` |
| 16 | **Workers** | Table (cards on a phone) | Name, kind and owner, isolation, state, load, harnesses, pool | empty, a worker offline, sign-in needed | WRK-4, WRK-5, WRK-9, WRK-20 | `/workers` |
| 17 | **Worker** | Tiles; harnesses and accounts; running here; limits and labels | Section 6.5 | offline, draining | WRK-5, WRK-7, AGT-4 | `/worker/atlas` |
| 18 | **Add a worker** | Three-step dialog: Code · Confirm · Done | Section 6.5 | wrong or expired code | WRK-3, D34 | `?dialog=pair` |
| 19 | **Sign in to a harness** | Three-step dialog: Account · Terms · Sign in (a terminal) | Section 6.5 | subscription or API key; unofficial client warning | AGT-4, WRK-17, D28, D33, D36 | `?dialog=signin` |
| 20 | **Usage and budgets** | Tiles; by team; budgets; your accounts | Section 6.7 | 80% reached, paused at 100% | AGT-9, GOV-1, GOV-2 | `/usage`, `?dialog=raise` |
| 21 | **Settings** | Section list beside a page (a list that pushes on a phone) | Section 6.8 | | NTF-2, AGT-10, GOV-3, GOV-11, IAM-2, GIT-1, GIT-9, MCP-3 | `/settings/notifications` and siblings |
| 22 | **Empty instance** | A five-step checklist in the normal shell | Section 6.9 | each step done, current or locked | INS-2 | `/welcome` |
| 23 | **Desktop additions** | Tray menu, native notification | Section 12 | | DSK-1, DSK-2 | `/desktop` |
| 24 | **More** (phone) | A list | Usage, notifications, accounts, settings, pause all | | WEB-4 | `/more` |
| 25 | **Project** | Header; tabs Teams · Issues · Context · Settings | Section 6.4 | no team yet; paused; with and without a repository | WEB-2, WRK-9, WRK-13, CTX-9, CTX-10, GOV-1, GOV-9, IAM-4, NCW-1 | `/project/GRM`, `/project/LCH`, `/issues`, `/context`, `/settings` |
| 26 | **Add a project** | Three-step dialog: Project · Staffing · Setup | Section 6.4 | repository, plain remote, no repository; staffed by a tree, by one team, or by nobody yet | NCW-1, GIT-1, ORG-1 | `?dialog=project` |
| 27 | **Team templates** | A browser in Settings: the templates on the left, the selected one on the right | The tree the template hires, with the range on each branch; where it is hired; Hire, Export, Import | one team; a tree | ORG-2, ORG-3, TEAM-18 | `/settings/templates` |
| 28 | **Organization: chart** | People at the top, then teams in reporting order; an outline on a phone | Per team: status sentence, current issue, roster, harness, its project (own or inherited), whether it hires, whether it was hired on demand. A branch folds into a count | no teams; a folded branch | TEAM-5, WEB-3 | `/org` |
| 29 | **Staffing** | The first block of a managing team's settings | Mode; a range per kind of team; budget; what hired teams run on; dismissal (6.4) | only people hire; proposes; hires inside the ranges; a range at its top | TEAM-18, GOV-3 | `/team/mgmt/settings` |
| 30 | **A team hired on demand** | The team page with a banner; a mark in the sidebar, on cards and in the chart; a Dismissed list on its project | Who hired it, for which issue, when it will be dismissed; Keep this team; Hire again | working; dismissed | TEAM-18 | `/team/core2`, `/project/GRM` |
| 31 | **Ask to hire past the limit** | An ask card of kind Hire, in the inbox and in the issue | Why, the limit, the team that would be created, where it runs, who pays, its budget, what happens afterwards | | ISS-9, GOV-3 | `/inbox` |

Specified here but not drawn in the prototype: the sign-in page of the instance (exists in the app shell already), the member invitation page, and the Drive browser (P1).

## 6. Flows

### 6.1 The issue as a conversation

The issue view is the product. It has four parts.

**Header.** Key, title (click to rename), status, the team chip (click to reassign or hand over), a menu (copy link, pause issue, move issue, change project, cancel) and the pane toggle.

**Conversation.** One column, newest at the bottom, with five kinds of entry:

| Entry | Looks like |
| - | - |
| A person's message | Round avatar, name, time, the text in a soft bubble, and its receipt (4.4). It appears when the team has read it; until then it is in the pending strip. |
| A team's message | The lead's square avatar, its name and role, time, plain text without a bubble. Streams while it is written. |
| Work | One collapsed line per stretch of work: "Worked for 4m 31s · 16 steps" with the avatars of the subagents involved. Open, it lists steps: a thought with its duration, a tool call with its target and time, and one **subagent card** per subagent with its brief, its own steps and a link to its full session. A running step shows a spinner and a running clock. |
| An ask | The card of 4.3, in place. Answered asks collapse to one line: "You approved the merge · 14:09". |
| A system line | A divider or a single sentence: "Run 3 · started by your comment · 14:02", "mira-mbp went offline at 14:03. Nothing is lost…", "This issue moved to atlas at 13:58. oh-my-pi could not resume the session there, so Rivet continues in a new session that starts from a summary of this conversation, not from its earlier memory." |

Runs are divided by a thin header naming the trigger: assignment, your comment, CI result, a timer, an answer. That header carries the outcome once the run ends (finished, waiting on…, needs you, failed, stopped by…) and the run's time and tokens.

While a run is live the view sticks to the bottom; scrolling up releases it and shows a "Jump to live" pill. Reasoning is shown as a summary line ("thought for 8s"); the text of the reasoning summary opens on click and is off by default in the Session pane's filter.

**Status line and composer.** Section 4.2 and 4.4. The composer's lower row holds, left to right: attach; **to whom** (the team, or "note for people"); **the harness, model and effort** in force for the lead (the model and effort can be overridden for this issue, AGT-6; the harness cannot, and the chip says so); **the worker** with its online dot (click to move the issue); and the send button. These chips are the answer to "who exactly will read this, with what, where" and they are always visible, never behind a settings page. On a phone only the first chip stays; the others move into the pane sheet.

**Context pane.** Four tabs.

| Tab | Holds |
| - | - |
| Overview | Properties (status, team, priority, project, labels, parent, responsible member). **Deliverables**: each pull request, document or file with its state and, for a pull request, its checks one per line with duration and the commit they passed at. **Runs**: every run with trigger, outcome, time and tokens. **This run**: worker, account ("Mira · Claude Max", with "At own risk" where D28 applies), the account's limit as last seen, usage so far. |
| Session | The agents on this issue as a tree (lead, then subagents) with runs, steps and tokens each; choosing one filters the conversation to that agent's full session (RUN-10). Filters: steps and tool calls, reasoning summaries, full tool output. Usage on this issue with cost marked *Estimate* on a subscription. Where the session is stored and whether it can resume elsewhere. Copy link to this moment. |
| Changes | The workspace's uncommitted and committed changes: files with +/− counts, the diff of the selected file, the checkpoint time, and the pull request with its head and checks. Inline comments on lines are P1 (RUN-13) and arrive as comments on the issue. |
| Context | What this run was told: the agents, the rules compiled for each with their load mode and owner, the bundle's time. If a rule changed after the run started, a notice says the run keeps the context it started with and the new text applies from the next run. Links to the team's effective context. |

**States of the issue view** (all in the prototype under `?run=`):

| State | Conversation | Status line and composer |
| - | - | - |
| Live run | Streaming message, open work block | Working + Stop; button says Steer |
| Needs you | The ask card is the last entry | Needs you + Show; button says Send |
| Stopped | "You stopped this run at 14:06. The session and the workspace are saved. Nothing runs on this issue until you resume it." | Stopped by you + Resume |
| Worker offline | "mira-mbp went offline at 14:03. Nothing is lost: the worker keeps its events and sends them when it reconnects. On a personal worker a run waits as long as it takes." | Worker offline + Move issue |
| Waiting on a limit | "Run 3 ended at 14:06 because your Claude Max limit was reached. It resumes by itself at 16:40…" | Waiting on a limit + Use an API key (opens the limit ask) |
| Paused by budget | "Run 3 was stopped at 14:06: Core team reached its weekly run-time budget (20 h)…" | Paused by budget + Raise the limit |
| Session re-seeded | The sentence above about the new session | as live |
| Failed | The error in words, what was tried ("2 of 2 attempts"), the last 20 lines of harness output on demand | Failed + Retry |

### 6.2 Giving work to a team

There are three ways, and they converge on the same thing: an issue assigned to a team (ISS-4, ISS-10, TEAM-15).

1. **From anywhere:** `C`, the pencil in the sidebar, the palette, or the desktop global shortcut opens **New issue**. One text box ("What needs doing? One sentence is enough."). In the header: the project, preset to the one the person is in. Under the box: that project's teams as chips, each with its lead's avatar, and priority. Changing the project changes the teams offered, because an issue can only be given to a team of its project. The title is written from the first line and can be changed later; the footer says the key the issue will get ("Becomes GRM-146"). Before sending, one line says where the issue lands: "Core team is working on GRM-142. This will be 3rd in its queue, after GRM-143. **Management is free.**" The button names the team: "Give to Core team". `⌘⏎` sends.
2. **From a team's chat:** if the team is free, the composer says "Give Management something to do", the button says **New issue**, and the hint says "Opens a new issue for Management. The title is written from your first line." If the team is working, the composer steers its current issue, and says so ("Steer Core team on GRM-142"); the queue beside it has "New issue" for work that should wait its turn.
3. **By delegation:** a team or a person breaks an issue into sub-issues for other teams (ISS-6). In the conversation this is a tool step ("`issue_create` GRM-143 · Show the key fingerprint…") and the parent's Overview lists children with their status sentences. A managing team does this with every issue it takes: it gives the work to a free team under it, or, when its staffing allows, hires another team to work in parallel (6.4).

The **team's Chat tab** is where a person "talks to a team". Its left column lists the team's issues in the order that matters: *Now* (the one active issue), *Needs you*, *Up next* (the queue, numbered), *Waiting*, *Done*. Its right side is the selected issue's conversation with the same composer as the issue view and an "Open issue" link. So TEAM-17's "current issue first, queue and past issues one step away" is literal.

### 6.3 Inbox

Three tabs, in the order of urgency:

| Tab | Contains | An item is |
| - | - | - |
| **Needs you** | Every open ask addressed to me, newest first. The count on the sidebar and the app icon is this number. | An ask card with its buttons (4.3). |
| **Waiting on others** | Things I am responsible for that are stuck on another person or on a failure: an ask only Tomás can answer, a run that failed after its retries. | A card with the reason, who it waits on, and Nudge. |
| **Updates** | What finished or changed on issues I follow: done, merged, mentioned, issues created under mine. | One line each. Unread ones are bold; opening or `E` marks read. |

Acting from the inbox:

- A reversible answer applies at once, the card leaves the list, and a toast offers Undo for 5 seconds. The next card takes focus.
- An irreversible approval needs the second press on the same card (4.5).
- "Open draft" or clicking the title opens the issue. On screens wider than 1100 px the issue opens beside the list, at the ask, so a person can read the last message and the ask together and answer without leaving the inbox.
- Keys: `J`/`K` move, `A` approves, `D` denies, `1` to `4` choose an option, `O` or `⏎` opens.

Empty: "Nothing needs you. The gremlins have it. Anything that needs a decision shows up here and on your phone."

Read state and the three lists are kept on the server per member, so the phone, the desktop app and the CLI agree.

### 6.4 Projects and teams

**The organization chart.** The Organization page is the primary map: who answers to whom. It shows the same teams in two ways behind one switch, *Chart* and *By project*, and carries two actions, **Hire** and **Add a project**.

The chart starts with people. Each member who is responsible for a top team is a round node ("Mira Kovač · Owner · responsible for 4 teams") with that team under them, and under a team are the teams that report to it. The page's first sentence says what the lines mean: "Who answers to whom. Work comes down the lines as issues, and what blocks a team goes back up. A team works in its parent's project unless it has its own."

A team's node holds, top to bottom:

| Line | Shows |
| - | - |
| Lead avatar, name, status sentence | The same sentence as the sidebar row and the issue's status line. |
| Current issue | Key and title of what the team is on, and "+2" for the other open issues it has; "No open issue" when it is free. |
| Roster and harness | The agents' avatars and the harness name. |
| Project | A chip with the project's icon and name when the team has a project of its own; the words "in Gremlet" when it works in its parent's. |
| Marks | **Hires** on a managing team that may hire by itself. **On demand** on a team hired that way; its node also has a dashed outline. |

Clicking a node opens the team. Under a managing team a small control says how many teams are below it ("4 teams") and folds the branch. Folded, it carries what would otherwise be hidden: "4 teams · 1 needs you · 8 open issues". A legend under the chart explains the chips.

On a phone the chart is an indented outline of the same nodes with the same fold control. The outline is also the compact layout for a desktop window too narrow for the tree, or an organization too wide for it (about a dozen teams on one level). Nothing is panned or zoomed in M1. The desktop switch to the outline is specified here and not drawn.

The chart is for reading and for starting things. **Hire** opens the hire dialog, where "Reports to" places the new team in the tree. A team's settings name the team it reports to and link back to the chart.

**By project.** The second view lists every project as a section: icon (repository or folder), name, key, repository, open issues and "Hire a team"; under it the project's teams as cards. A team card has the lead avatar, name, purpose, roster avatars, the status sentence, chips for harness, worker and who pays ("Mira pays"), and the budget bar with its figure. Teams are in reporting order, and a team hired on demand has an **On demand** chip. "Add a project" is the page's primary action. A project with no team says so: "No teams yet. Issues in this project wait until a team is hired into it."

**Project page.** Header: name, key, repository, number of teams, open issues, default pool; **Pause project** and **Hire a team**. Four tabs:

| Tab | Holds |
| - | - |
| Teams | First a line that says who staffs the project: "Management staffs this project. It gives each issue to a free team, or hires another from the Development template to work in parallel: 3 of 3 development teams, so the next hire asks you first." It links to that team's staffing; a project nobody staffs says "People staff this project." Then the project's team cards in reporting order, a "Hire a team" card that names the templates, and **Dismissed**: teams that were hired on demand and let go, each with what it finished and "Hire again". |
| Issues | The project's issues grouped by status, filtered by its teams. "New issue" opens with the project set. |
| Context | The rules the project owns, each with who it is for and how it loads; then, for each team, how many of them reach it, with a link to that team's effective context (6.6). In a project with a repository the rules are files in it and "Propose a rule" opens a pull request (CTX-10). In a project without one they are edited here. |
| Settings | Name and issue key prefix ("keys already written in commits and comments keep working"); where the work lives (repositories, setup, what starts with each workspace; or the project Drive); who staffs it, with a link to that team's staffing; default pool; budget ("shared by its 3 teams; a team's own budget fits inside it"); approvals ("a project can only be stricter than the organization, and a team only stricter than its project"); visibility ("a team is never visible more widely than its project"); secrets by name; archive. |

**Adding a project.** Three steps in one dialog, because a project does nothing until someone works on it.

1. *Project*: where the work lives (a GitHub repository, another git remote, or no repository), name, issue key prefix.
2. *Staffing*: "Who works on it". The choices are the organization's templates, a tree first: **Product organization** ("A management team with development and writing teams under it"), **One development team**, **One writing team**, and **No teams yet** ("Hire them yourself, one at a time"). Beside the list, **This hires** shows exactly what the choice creates: the managing team, and under it each kind of team with its range ("1 at the start · up to 3"). For a tree, a three-way switch sets how more teams are hired ("Only I hire", "It proposes", "It hires inside the ranges"), and a sentence says what the choice means: "2 teams now. Management hires the rest when the work needs them, up to the top of each range, without asking. Beyond that it asks you." **Reports to** places the new teams in the tree: under nobody ("it reports to you") or under an existing managing team.
3. *Setup*: what every team hired now or later will use. The pool they run on, the responsible member ("Runs use this person's accounts unless an issue has another responsible member. The teams Management hires later get the same responsible member."), the harness for each kind of team, and the project's budget ("Every team's budget, including teams hired on demand, comes from inside it.").

The button says what happens: "Create Website with 2 teams". A project can be created with no team; its page then offers the hire.

**Team header** (on every tab): avatar, the project as a link before the name ("Gremlet / Core team"), status sentence, harness, worker, responsible member; **Pause** and **Move**.

**Roster editor.** Left, the agents: the lead first, then subagents, each with avatar, name, role and model. Right, the selected agent:

| Field | Behaviour |
| - | - |
| Name, avatar | The avatar is generated from the name; "Re-roll the gremlin" picks another. |
| Role | Free text; under it the handle (`eng-manager`) that rules are addressed to. |
| What it does | The description the lead reads to decide when to call this subagent; said so under the field. |
| Disciplines | Tags; with a link "See what Gasket is told" to the effective context for that agent. |
| Model, effort | From what the team's harness and the responsible member's accounts offer. |
| Tools | Checkboxes. Where the harness cannot enforce a limit, the row is marked "Not enforced by oh-my-pi" and a notice says what that means: the limit is written into the subagent's instructions, but the harness will not stop a call (CTX-17, AGT-18). |

Changes are saved explicitly ("Save", "Discard") and "apply from the team's next run"; a run in progress keeps the roster it started with.

**Hiring** (ORG-1, ORG-2, TEAM-18). Hiring is putting a template somewhere in the organization: into a project, under a team. The dialog is opened from a project (its page, its row in the sidebar, the By project view), from the chart, or from a template, and its title names the project: "Hire into Gremlet". Three steps:

1. *Template*: the project, changeable, with what it means ("The team works only in this project: in checkouts of gremlet/gremlet, on this project's issues, under its rules."). **Reports to**: nobody ("it reports to you") or a managing team, preset to the team that staffs the project. Then the organization's templates on the left. Each says who is in it, and is marked **Tree** if it hires more than one team; otherwise it shows how many teams of this project came from it ("3 here"), or whether it is built in or the organization's own. On the right, **This hires** shows what the selected template creates before anything is created: one team, or the managing team with each kind of team under it and its range. A sentence under it counts: "2 teams now, in Gremlet, reporting to you. Management may hire the rest on demand, inside these ranges, without asking." Below the list: "From a file" and "From scratch".
2. *Setup*: name; **harness** ("Every agent of the team runs on it."); runs on (a worker or pool, with free slots; the project's default pool is offered); responsible member ("Runs use this person's accounts."); budget. If the responsible member is not signed in to that harness on that worker, a warning says so and links to the sign-in: "The team can be hired now, but it cannot run until you sign in there." For a tree, the same choices apply to every team hired now and later, and the help under each field says so.
3. *Review*: the team and its template; the project and where the team will work; the roster with avatars; harness and worker; who pays; the budget and the project budget it sits inside; the rules that come with the template and the project's rules on top; and the button "Hire Core team 3". For a tree the review lists every team that is created now and every range, so nothing is hired that the review did not show. A line says the team is a copy of the template.

**Staffing** (the owner's decision of 2026-12-01; assumptions in section 17). A managing team can be allowed to hire the teams under it by itself. The setting is the first block of that team's settings, because it is the largest thing the team may do without a person.

| Part | Behaviour |
| - | - |
| Mode | **Only people hire**: the team gives work to the teams it has. **Proposes**: it asks for each team it wants, and nothing is hired until a person approves. **Hires inside the ranges**: it hires without asking up to the top of each range, and asks beyond it. One sentence under the switch says what the chosen mode means. |
| Ranges | One row per kind of team the managing team has under it, taken from its template: "Development teams · in Gremlet · 3 now · at the top of the range", with two numbers, **standing** and **up to**. Standing teams always exist. Between the two numbers the managing team hires and dismisses as the work needs. |
| Budget | "Inside each project's budget": a hired team gets its budget from inside its project's. When nothing is left, hiring stops and the managing team asks. |
| Hired teams run on | The harness and the pool, with who answers for them: "The person responsible for Management is also responsible for a team it hires. A run is paid by the member responsible for its issue, as for any team. If the pool is busy, the hire goes ahead and its first run waits its turn." A busy worker is ordinary queueing. The hire becomes an ask only when the team could never run: the pool has no worker, or nobody who would pay is signed in there. |
| Dismissal | "After a day with no open issue. Only teams hired on demand, and never below the standing number. Their issues, conversations and sessions are kept." |

A change applies from the next issue the managing team takes up, and the toast says so. The project shows the same facts from its side: the line at the top of its Teams tab and "who staffs it" in its settings both link here.

For each issue it takes, the managing team gives the work to a free team under it. If none is free and a range has room, it hires another from the template to work in parallel. The hire is a step in the conversation of the issue that caused it, and the new team's first issue says why the team exists: "Sprocket of Management hired Core team 2 for this issue 12 minutes ago: Core team had two issues queued behind GRM-142, and the staffing range had room for one more development team." The inbox's Updates tab gets one line: "Management hired Core team 2 for GRM-144 · On demand, from the Development template · 3 of 3 development teams under Management". Nothing asks the person.

**Teams hired on demand.** Such a team is an ordinary team: it has a page, a queue, a roster and a budget, and a person can talk to it. Three things mark it.

- A small bolt follows its name in the sidebar, and an **On demand** chip is on its card and on its chart node.
- Its page opens with a banner: "Hired on demand. Sprocket of Management hired this team 12 minutes ago for GRM-144, inside its staffing range. It is dismissed after a day with no open issue." The banner's button, **Keep this team**, makes it a standing team.
- When it is dismissed it leaves the sidebar and the chart and moves to **Dismissed** on its project's Teams tab: "Docs team · Writing template. Hired on demand on Thursday, dismissed on Friday after a day with no open issue. It finished GRM-118 and GRM-126; their conversations and sessions are kept." **Hire again** brings it back. Its issues keep their links to it.

**At the limit.** When the managing team wants a team beyond the top of a range, or any team in the Proposes mode, it raises an ask of kind Hire (4.3) on the issue that needs the team. Like every ask it goes to the member responsible for that issue, and an admin can always answer. The card shows everything that would be created, and nothing is created that the card did not show. It shows all of its facts wherever it appears, also in the phone's inbox, where other cards show their first three:

| Fact | Example |
| - | - |
| Title | Hire "Web team 2" into Gremlet as a 4th development team |
| Why | GRM-138 and GRM-139 wait on Web team; Core team and Core team 2 are busy |
| Limit | Management has 3 of 3 development teams. You set the range. |
| Team | Development template: lead, engineering manager, developer, QA |
| Runs on | Claude Code on atlas, in containers · 4 of 8 slots free |
| Pays | Mira's Claude Max: she is responsible for GRM-120, where this work comes from |
| Budget | 10 h a week, inside Gremlet's 55 h (31.9 used) |
| Afterwards | Dismissed after a day with no open issue. The range stays 3. |

**Approve** hires that one team and leaves the range as it is. It needs the second press ("Hire as a 4th team"), because the new team's runs spend a person's accounts (4.5). The Pays line names that person: the member responsible for the issue the work comes from, as for any run. **Deny** sends the managing team back to the teams it has. A typed reply can go with either answer, which is how a person says "not this, but that". While the ask is open the work waits in an existing team's queue, and its status sentence says what it waits for. The same card serves any hire that has to ask, for example in an organization whose approvals set "Hire a team" to "Asks first".

**Templates** (ORG-2). A template is a team without a project: a lead, a roster, the rules the team owns, its routines; no secrets and no memory. A template can also be a **tree**: a managing team's template, and under it other templates taken by reference, each with a range. The range says how many teams of that kind stand from the start and how many the managing team may reach by hiring on demand ("1 at the start · up to 3"). "Product organization" is the built-in tree: a Management team with Development teams (1 to 3) and Writing teams (0 to 1) under it.

Templates belong to the organization and live in Settings → Team templates, which is a browser: the templates on the left (built in, the organization's own, and trees marked **Tree**), the selected one on the right. The right side shows the tree the template hires, exactly as the hire dialog will show it, a paragraph on what the ranges mean, where the template is hired now ("Hired as Management and the 4 teams under it"), and **Hire…**, **Export** and "Import a template file". Picking a template and hiring it is M1. In M1 a tree is one managing team with templates under it, composed from the templates that exist; an editor for deeper trees comes later (section 14), and the browser says so. A template is made from a team: team Settings → "Save as a template". Hiring makes a copy. A later change to the template does not reach teams already hired from it, and a team's Settings say which template it came from. This is how one kind of team exists in several projects: one template, one team per project, each with its own queue, memory and budget.

**Pause and resume** (TEAM-9, GOV-9). Pause a team: "Its run on GRM-142 stops now, after saving the session and the workspace. Nothing new starts until someone resumes the team." Two facts: the queue stays as it is; answers to waiting issues are kept and read after resume. Reversible, so the dialog is short and the toast offers Undo. The paused team's gremlin is asleep everywhere it appears. **Pause project**, on the project page, pauses every team of that project the same way with one Undo. **Pause all teams** (Settings → Security, More on the phone, the palette) lists what stops and what is held and uses the destructive button; while it is in force a banner on every screen says who paused and when, with "Resume all".

**Move** (TEAM-10, WRK-12). The dialog is a preflight, not a form:

1. Choose the target worker or pool.
2. A checklist runs against it: the harness and version are there; workspace slots are free; **every member whose subscription the team uses is signed in on the target** (D30); the harness can resume a moved session, or it cannot and the issues will continue in new sessions seeded from their conversations (D32).
3. Three lines say what travels (sessions; commits, including unpushed ones; staged, unstaged and untracked files; the roster, rules and memory), what stays behind (subscription logins, ignored files, large untracked files, files outside the workspaces, running processes), and that the team is held while moving so nothing is interrupted.
4. A failed check blocks the button, names its cause and offers the fix in place: "Sign in" if the account is mine, "Ask Tomás" if it is someone else's, "Finish or abort the merge in GRM-141's workspace first" if a workspace is in the middle of a merge or rebase.
5. Progress is a list of steps (held, saved, restoring 2 of 3, resume the queue). The dialog can be closed; the team page shows progress and the result.

Moving one issue is the same dialog scoped to that issue, from the worker chip in the composer.

### 6.5 Workers

**List.** One row per worker: icon by kind (laptop, server), name, a line "Personal · Mira Kovač · Worktree" or "Server · organization · Containers", state, load ("2 of 3 workspaces" with a bar), harnesses installed, pool. A harness that someone must sign in to is flagged on the row ("Sign-in needed"). The sidebar shows the number of workers online.

**Worker page.**

- Tiles: workspaces in use, CPU, memory, worker version and whether it is the desktop app or the CLI.
- **Harnesses and accounts.** Per harness: version and whether it is pinned; then one row per account that could run here: the member, the account ("Claude Max", "Anthropic API key") and its state on *this* worker: "Signed in here", "API key · works on any worker", or "Needs sign-in" with **Sign in** if it is mine and **Ask Tomás** if it is not. The block's header says the rule once: "A subscription login exists only on the worker where its owner signed in."
- **Running here.** The issues with a workspace on this worker, with status.
- **Limits and labels.** Workspaces at once, pool, labels.
- A personal worker says who may run on it and repeats the statement from pairing: its agents "run as Mira's own user and are not confined to their workspaces. Only Mira's runs are placed here."
- Header actions: **Drain** (take no new runs; the current ones finish), and in the menu Rename, Revoke.

States: *offline* ("Last seen 14:03. 2 runs wait for it." with Move their issues), *draining*, *version behind* ("0.3.0, the platform expects 0.3.1" with the update command).

**Adding a worker** (WRK-3, architecture 4.2). One dialog, three steps:

1. *Code.* Two choices. **This computer**: in the desktop app, one click, no code. **Another machine**: a command to copy that installs the worker and prints a code, and a field for the code (two groups of four, typed or pasted, case does not matter). Under the field: "Codes last 10 minutes and work once. Never enter a code someone sent you: it lets a machine run your organization's agents."
2. *Confirm.* What the worker reported about itself: host name, operating system, architecture, and its key fingerprint, with "Check that these match what the worker printed." Then: the worker's name (the host name, editable), belongs to (me, or the organization), pool, workspaces at once. A tick is required: "This is the machine I am setting up right now." For a personal worker this step carries the D34 notice: "On your own computer an agent is not confined to its workspace. It runs as your user and can read and change what you can."
3. *Done.* "atlas-2 is online. It has no harness signed in yet. A team can run here once someone signs in to its harness." with **Sign in a harness** as the next action. The worker's own terminal confirms back ("paired with Gremlet HQ as atlas-2"), so the person at the machine sees the same result.

Errors are specific: the code is wrong, expired, or already used; the worker's version is too old to pair.

**The sign-in terminal** (AGT-4, D33, D36). Subscriptions are signed in by their owner, through the harness's own flow, on the worker. The dialog:

1. *Account.* Harness, worker, and how to pay: **A subscription** ("You sign in yourself, in the harness. The login stays on this worker.") or **An API key** ("Works on every worker, including ones created on demand. Recommended for heavy unattended use.").
2. *Terms.* For a subscription: the provider's terms in two sentences and the recommendation, the line "Gremlet never sees, stores, or moves this login. It lives in Codex CLI on this worker.", and a tick "I have read the provider's terms and this is my own account." For a subscription used through oh-my-pi the notice is the stronger one of D28 (not the provider's official client; the provider may restrict or ban the account) and the tick is recorded.
3. *Sign in.* A terminal that runs exactly one command, shown above it ("This terminal runs one command, `codex login --device-auth`, and closes when it exits."). The harness prints its link and code; two buttons, **Copy the code** and **Open the page**, save the person from selecting text in a terminal. "Nothing typed here is recorded." The terminal closes itself when the command exits, and the account's row turns to "Signed in here". If the command fails, its last lines stay visible with Try again.

In the desktop app, when the worker is this computer, the same dialog hosts a native terminal and the provider's page opens in the person's own browser.

**Limits and accounts.** A limit is a fact about a member's account, observed by the harness. It appears in four places with the same wording and the time it was seen: the issue's context pane, the team card, Usage, and Settings → Accounts and limits. What happens at a limit is the member's choice, made once in Settings (6.8) and offered again in the moment by the Limit ask: wait for the reset, or continue on the API key ("Billed by Anthropic per token. Run 3 so far would be about $0.90. The session continues where it stopped. Back to Claude Max when the window resets."), with "Always fall back to this key when Claude Max is limited".

### 6.6 Context: what an agent is told

The Context tab of a team answers three questions, one per sub-tab.

**Effective context: "what is this agent told, and why?"** (CTX-16). Left: choose the agent (the lead or a subagent) and, optionally, an issue label, because trigger rules depend on labels. Right: the compiled context for that choice, grouped by how it is delivered:

- **Always** ("in the system text of every run"), **Index** ("a one-line description; the agent opens the full text when it needs it"), **Trigger** ("delivered when the agent picks up an issue with a matching label").
- Each rule is a row: key, one-line description, size, and four chips that explain *why it is here*: the owner (Gremlet, the organization, the project, the team), the source and version ("Platform · v3", "Repository · 9c41e7a", "Roster", "Built in"), who it is addressed to ("to Everyone", "to disciplines: engineering", "to role developer"), and how this harness receives it ("System text", "Read by oh-my-pi itself", "Toolset: rule_read").
- A locked rule shows a lock; a rule that a narrower owner replaced shows what replaced it.
- A budget meter: "Always text: 8.4 of 16 KB. Over the limit, the narrowest owner's largest rules become index rules; text is never cut." A rule that had to be shortened for a harness with a hard limit is marked "Truncated" with the limit that caused it. Rules that do not apply to this agent are listed below, folded, each with the reason ("addressed to role qa").
- A notice at the top states the harness's limits in plain words (CTX-17): "oh-my-pi delivers always rules as system text. It has no way of its own to list index rules, so they come through the Gremlet toolset."

**Rules: "what does this team own, and what does it inherit?"** The team's own rules as rows (key, description, version, who changed it, load mode, addressed to), a **New rule** button, any proposal waiting for approval as a Rule change ask with its diff, and the rules from broader owners, read-only here, with links to where they are edited (organization rules in Settings; project rules in `.gremlet/rules/` in the repository, changed by pull request).

**The rule editor.** Key ("A rule with the same key as a broader one replaces it for this team."), description, load mode as three explained choices (Always, Index, Trigger), who it is for (disciplines and roles; "Within a line any value matches; every line that is filled in must match. An empty line matches everyone."), the text, and a live **Who gets this** line that resolves the selector against the roster: "Fizz, Snag · 2 of 4 agents in Core team. Not Rivet, not Gasket: their roles are not listed." The footer says when it applies: from the next run of each agent. Every rule has its versions and a rollback (CTX-14).

**Memory: "what has this team learned?"** (CTX-12). A notice says what memory is: "Rivet writes these itself, without asking. It sees each entry's description at the start of a run and opens what it needs. Subagents have no memory: they know what Rivet puts in their brief." Then the entries: key, description, who wrote it and in which run, when; entries a person pinned to always load are marked. A person can add, edit and delete entries; deleted ones are kept and can be restored. The count shows the limit ("5 of 200 entries").

The issue's Context pane (6.1) is the same information for one run, frozen at the moment the run started. A project's Context tab (6.4) is the same information from the other side: the rules the project owns, and which of its teams each one reaches.

### 6.7 Usage, budgets, limits

**Usage and budgets** has four blocks:

1. **Tiles** for the period (this week / this month): run time, tokens, runs, cost. Cost carries the badge **Estimate** whenever any of it comes from a subscription: "Subscriptions have no per-token price. This is what the same tokens would cost on the API."
2. **By project and team**: a row per project with its budget for the period, then its teams in reporting order: run time, tokens, runs, cost, and the team's budget as a bar with its sentence ("81% of 20 h a week · you were told at 80%").
3. **Budgets**: every budget as scope, measure, period, bar and state: *Within budget*, *80% reached*, or *Paused N issues* with **Raise**. "New budget" asks for exactly those four things (GOV-1). Budgets nest: a team's budget fits inside its project's, and a project's inside the organization's; reaching any of them pauses that scope.
4. **Your accounts**: each account with its limit as last seen and a link to the order and fallback settings. A footnote keeps the figures honest: "Limits are what the harness last reported. An account used outside Gremlet moves without Gremlet seeing it."

**Thresholds** (GOV-2): at 50% an update, at 80% a notification and an amber bar, at 100% the scope is paused: its running run is stopped with session and workspace saved, the issue shows "Paused by budget", and the people who can raise the budget get a Budget ask. **Raise** is a small dialog: the budget, what is used, what is paused and since when, the new limit, and whether it applies from now on or for this period only. Its button says what it does: "Raise to 60 and resume". It also says who may: "Web team cannot raise its own budget; this needs you or another admin."

Colour is never the only signal on a bar: every bar has its figure and, past a threshold, a status word and icon.

### 6.8 Settings

Two groups, so that nobody has to wonder whether a switch is theirs or everybody's.

**You**

| Section | Holds |
| - | - |
| Appearance | Mode (system, light, dark); the theme, picked from a gallery (below); gremlin motion; the tab strip on the web. |
| Notifications | A matrix of events by channel (section 8); push on this device; quiet hours. |
| Accounts and limits | Per provider: my accounts in order, each with where it is signed in and its limit; "Route between my subscriptions" (off by default, D31, with the provider-terms notice shown and recorded on turning it on); "Fall back to my API key" (off: wait for the reset; on: continue on the key, which costs money). The lead sentence: "Your own subscriptions and keys. Runs you are responsible for use them, in this order. Nobody else's work ever does." |

**Themes** (the owner's decision of 2026-12-01, which replaced the choice of one visual direction). Gremlet has many themes and a person switches between them. Appearance opens with the sentence "How Gremlet looks to you. Nobody else sees your choice."

- **Mode** is the first control: System, Light, Dark. It is apart from the theme because every theme has both.
- **The gallery** is a grid of cards, one per built-in theme. Each card is a small picture of the shell drawn in that theme's own colours, type and corners, in the current mode: a sidebar, a title, two lines of text, a gremlin, the status colours and the primary button. Under it are the theme's name and one sentence. The default theme and the high-contrast theme carry a chip that says so.
- **Choosing a card applies the theme at once**, with no Save: looking at it is the only way to judge it, and choosing another card is the way back. The gallery is a radio group, so the arrow keys move through it and each move applies.
- The command palette has **"Change the theme"**, which opens this page.
- The choice is personal and is kept on the device, as the mode is today (architecture section 12.1).

A theme changes colour, type and the shape of corners. The layout, the components, the words and the meaning of every status are the same in all of them, so nothing in this document depends on the theme. The built-in themes, what a theme may set and the contrast each must reach are in [themes.md](themes.md).

**The organization** (admins; members see it read-only)

| Section | Holds |
| - | - |
| Members | People, roles, what each is responsible for; invite by link ("works once and lasts 7 days"). |
| Team templates | A browser of the organization's templates, single teams and trees: what each hires, where it is hired, Hire, Export, Import (6.4). |
| Approvals | The gated actions (merge, publish or deploy, send a message outside, delete what cannot be restored, hire a team, spend above a budget), each set to Allowed, Asks first or Never; a team or a project can only be stricter. Two rows are locked with the reason: changing a rule or a skill always asks, "an agent never widens its own powers without a person". |
| Rules | Organization rules and the list of disciplines. |
| Git and connections | The GitHub App with a **Test** button that reports which step worked; the plain git remote as the always-available fallback. |
| Security | Subscription logins through unofficial clients (Allowed or Forbidden, GOV-11, with what each does to existing accounts); Pause all teams; the address of the Gremlet toolset for other clients (MCP-3). |

Every setting that changes what an agent may do says when it takes effect (now, or from the next run) and writes to the audit trail.

### 6.9 From an empty instance to a working team

The first screen after creating the admin account is the normal shell with an empty sidebar ("No projects yet") and one page: **"Nobody home yet. Five steps from an empty instance to teams that work while you do something else. About ten minutes."**

| Step | What it opens | Done when |
| - | - | - |
| 1. Create your organization | (done by the setup wizard, INS-2) | Always done on arrival |
| 2. Add a worker | The pairing dialog; in the desktop app the first choice is "This computer" | A worker is online |
| 3. Sign in a harness | The sign-in dialog on that worker | One account works there |
| 4. Add a project and pick its staffing | The Add a project dialog (6.4). Where the work lives: a repository (GitHub App or a plain remote) or "just a folder for documents". Then who works on it: a managing team with teams under it, or one team, from a template, with the worker and account from steps 2 and 3 preselected. Required: teams are hired into a project, so there is always at least one. | A project exists and has a team |
| 5. Give it its first issue | New issue in that project. "One sentence is enough. A managing team gives it to a free team, or hires one." | The first run starts |

Only the current step has a button; done steps are ticked and later ones are dimmed, so there is one obvious thing to do. Each step can also be done from its normal place and the checklist notices. After step 5 the page says "That is everything. Your team is working. You will hear from it when it needs a decision." and links to the inbox; the checklist then disappears from the sidebar. Below the list, one line for people who prefer to ask: "You can also set all of this up by asking: connect any MCP client to this instance and say what you want."

A person invited to an existing organization skips to a shorter list: sign in a harness on a worker they may use, then "Say hello to a team".

## 7. Keyboard and the command palette

One model on web and desktop. Shortcuts never fire while a text field has focus, except the ones with a modifier.

| Keys | Does |
| - | - |
| `⌘K` | Command palette |
| `C` | New issue |
| `G` then `I` / `S` / `O` / `P` / `W` / `U` / `,` | Go to Inbox / Issues / Organization / Projects / Workers / Usage / Settings |
| `/` | Focus the composer |
| `⏎` · `⇧⏎` | Send (steer while a run works) · new line |
| `⌘⇧⏎` | Send as an interrupt |
| `⌘.` | Stop the run |
| `J` / `K` | Next / previous in a list or the inbox |
| `A` / `D` | Approve / deny the selected ask (an irreversible approval still needs its second press) |
| `1` to `9` | Choose an option of a question |
| `E` | Mark read |
| `⌘\` · `⌘B` | Show or hide the context pane · the sidebar |
| `⌘W` · `⌘1` to `⌘9` | Close the tab · go to tab N |
| `Esc` | Close the menu, dialog or sheet; then leave the composer |
| `?` | The list of shortcuts |

On Windows and Linux `⌘` is `Ctrl`. Shortcuts are shown next to their command in menus, tooltips and the palette, which is how people learn them.

**The palette** is one field: "Search issues and teams, or type a command". Empty, it lists *Go to* (with their shortcuts), *Teams* ("Chat with Core team"), and recent issues. Under them come *Actions*: New issue, Hire a team, Add a worker, Pause all teams, Change the theme. Typing searches issues by key and title, teams and settings, and adds actions on the current object ("Pause Core team", "Move GRM-142 to another worker", "Copy link"). A key such as `GRM-142` jumps straight to it. Text that matches nothing offers **"New issue: …"** as the first result, so the palette is also the fastest way to give work (ISS-10). Commands that are gated or irreversible open their dialog; the palette never executes them directly.

## 8. Notifications

The rule is PRD principle and NTF-1: a notification names exactly what the person must do, or it is not sent as a push.

| Event | Inbox | Push | Default wording |
| - | - | - | - |
| An ask for me (approval, question, secret, manual step, limit, budget, hire) | Needs you | on | "Core team asks to merge gremlet#31 · GRM-142 · 5 of 5 checks passed" |
| A deliverable is ready for my review | Needs you | on | "Management submitted the launch post, second draft · LCH-12" |
| A run failed on an issue I am responsible for, after its retries | Waiting on others / Needs you | on | "Web team's run failed on GRM-139 · Codex CLI exited with code 1" |
| A budget reached 80% or paused work | Updates / Needs you | on | "Web team is paused: 40 of 40 runs today · 2 issues wait" |
| A limit made a team wait | Updates | off | "Core team waits on your Claude Max limit until 16:40" |
| An issue I am responsible for finished | Updates | off | "Core team finished GRM-137 · gremlet#28 merged" |
| Someone mentioned me | Updates | on | "Web team mentioned you on GRM-141" |

- **Channels in M1**: the inbox and web push (NTF-2). The settings matrix shows email as "Later" so the model is visible from the start.
- **Actions on a push** (where the platform allows them): the reversible answer and Open. An irreversible approval is never a push action; its button is "Review and merge", which opens the ask.
- **Grouping**: several events on one issue within a minute become one notification with the latest state. An ask that was answered elsewhere withdraws its notification.
- **Quiet hours**: nothing is pushed between the hours the person sets; it still waits in the inbox. Asks are never dropped.
- **Web push on an iPhone** works only for an installed web app. Settings says so in one sentence and shows the two taps: "On an iPhone, add Gremlet to the Home Screen first; then push works from your own instance with no other service."
- **Permission** is asked for only after the person presses "Turn on", never on first load.
- The app icon badge and the desktop tray show the count of open asks, and nothing else.

## 9. Voice and microcopy

Gremlet writes like a competent colleague: short, specific, calm. Rules:

1. **Say what happened, what was kept, and what happens next.** "Run 3 was stopped at 14:06: Core team reached its weekly run-time budget (20 h). The session and the workspace are saved. Raising the limit resumes it."
2. **Buttons are verbs with their object.** "Give to Core team", "Pair this worker", "Raise to 60 and resume", "Merge into master", "Quit and let them wait". Never "OK", "Yes", "Submit", "Confirm".
3. **Name the actor.** "Paused by Tomás", "Stopped by you", "Rivet proposes". The platform never hides behind the passive.
4. **Exact figures with their unit and their age.** "16.1 of 20 h", "62% of the 5-hour window · seen 14:05", "about $0.90".
5. **No jokes where risk is.** Approvals, budgets, limits, errors, security and anything about money or accounts use plain statements (PRD 7.1). The gremlin voice is allowed in exactly three places: empty states ("Nothing needs you. The gremlins have it."), onboarding ("Nobody home yet"), and names.
6. **No blame, no alarm.** No "Oops", no "Error!", no exclamation marks. An error says what failed and what to do.
7. **Sentence case everywhere.** No title case, no trailing full stop on labels and buttons, a full stop on sentences.
8. **Times**: relative under a day ("4m", "3h"), then a weekday and time, then a date. A deadline or a reset is always an absolute time in the person's time zone ("resets at 16:40").
9. **Words we use / do not use**: sign in (not log in), worker (not device), pause and resume (not suspend), stop (for a run), needs you (not action required), team (not agent, when the team is meant).

All interface strings are in the message catalogue from the first screen; nothing is hard-coded.

## 10. Motion

Motion says that something is alive or that something moved, and nothing else.

| Where | Motion | Duration |
| - | - | - |
| A working status icon | A ring that turns | 1.1 s, linear, continuous |
| Streaming text | A block caret at the end of the line | blink 1 s |
| A working gremlin | Blinks, occasionally shifts a pixel | every 4 to 7 s; off in settings |
| A work block opening | Height and opacity | 160 ms, ease-out |
| Dialog, sheet, menu, toast | Fade and 4 px rise; a sheet slides from its edge | 140 to 200 ms |
| A card leaving the inbox | Collapses its height after the toast appears | 180 ms |
| New content arriving in a list | Appears in place, no slide; a "new" highlight fades | 600 ms |

No motion on navigation between views. No skeleton shimmer; skeletons are still. With `prefers-reduced-motion` every transition becomes instant, the ring is replaced by a static "working" glyph with the elapsed time ticking as text, and gremlins hold still.

## 11. Accessibility (WCAG 2.1 AA)

The target is conformance at level AA for every P0 surface. What the design does about each relevant criterion:

| Criterion | How it is met |
| - | - |
| 1.3.1 Info and relationships | One `h1` per view; landmarks for the sidebar (`nav`), the view (`main`) and the context pane (`complementary`); lists are lists, tables are tables with headers; form fields have visible labels. |
| 1.4.1 Use of colour | Status is icon shape + word + sentence; diffs have + and −; budget bars have figures and a status word; links in running text are underlined on hover and distinguished by weight. |
| 1.4.3 Contrast (text) | Every text token is at least 4.5:1 on the surfaces it is used on, in both modes of every built-in theme; the build of the themes fails otherwise ([themes.md](themes.md)). Measured values for the default theme are in the handoff; its lowest is the faint text on the page background in light, 4.68:1. One built-in theme, Chalk, holds every text at 7:1 or more. |
| 1.4.11 Non-text contrast | Input borders, focus rings and status icons are at least 3:1. Two known exceptions are listed below. |
| 1.4.4, 1.4.10 Resize and reflow | Sizes in rem; the phone layout is the reflow at 320 px; no horizontal scrolling except code and diffs. |
| 1.4.12 Text spacing | No fixed heights on text containers; rows grow. |
| 1.4.13 Content on hover or focus | Tooltips are dismissible with Esc, hoverable, and never the only place a fact lives. |
| 2.1.1, 2.1.2 Keyboard, no trap | Every control is reachable and operable by keyboard; dialogs and sheets trap focus while open and return it to the trigger on close; Esc closes. |
| 2.1.4 Character key shortcuts | Single-key shortcuts are inactive in text fields and can be turned off in Settings. |
| 2.4.3, 2.4.7 Focus order and visible focus | DOM order is visual order; a 2 px focus ring in `--ring` on every focusable element, never removed. |
| 2.4.1 Bypass blocks | "Skip to content" as the first focusable element. |
| 2.5.3 Label in name | Icon buttons have an accessible name equal to their tooltip. |
| 2.5.5 Target size (AAA, adopted on touch) | 44 px minimum on a phone; 28 px minimum with 4 px spacing on desktop. |
| 3.2.2 On input | Nothing irreversible happens on focus or selection; a choice applies on a button. |
| 3.3.1 to 3.3.4 Errors | Errors are text next to the field, say how to fix, and are announced; irreversible actions are confirmed (4.5); reversible ones can be undone. |
| 4.1.2 Name, role, value | Built on the accessible primitives the component library wraps; custom parts (the status line, the work block, the ask card) have roles specified in the handoff. |
| 4.1.3 Status messages | The status line is a polite live region that announces changes of state, not every tick; toasts are `role="status"`; an arriving ask is announced once. Streaming text is not announced token by token: the finished message is. |

Known exceptions, stated plainly:

1. **The primary button in light mode, in the themes with a pale accent** (Soot, Tide, Kiln, Machine room, Arcade). In Soot the lime fill is 1.2:1 against the page. The button is identified by its label (13.4:1 on the fill) and its position, which satisfies 1.4.11 as written, but its edge is faint. The handoff proposes a 1 px border in `--ring` in light mode as the safer default.
2. **A switch that is on, in light mode.** In Soot the lime track is under 3:1 against a white card; the state is carried by the knob's position and a dark knob, not by the colour.

Not designed and needed before a conformance claim: a screen-reader pass over the live conversation with a real harness, and high-contrast (forced colours) rendering of the pixel avatars.

## 12. What the desktop app adds

The desktop app is the web interface in a native window (DSK-1, D54): the same build, the same screens, the same shortcuts. It adds what only a program on the person's computer can do, and nothing in it is required: each addition has a web or CLI equivalent.

| Addition | Behaviour | Requirement |
| - | - | - |
| **This computer is a worker** | After sign-in the app offers to lend this computer: one click, no code. The confirmation shows the host name and key fingerprint and the notice that agents here run as the person's user and are not confined to their workspaces (D34). Starting at login is offered here and is off unless chosen. | DSK-2, WRK-20 |
| **Local worker status** | Workers shows "This computer" first, with what runs here. If the CLI's worker already runs on this account, the app shows that worker's state instead of starting a second one, and says so. | Architecture 12.5 |
| **Tray menu** | The gremlin with the count of open asks. The menu: the instance and its connection; the top three asks, each opening its issue; **This computer**: worker state, workspaces in use, what it works on; **Pause this worker** ("No new runs here; current ones finish"); **Keep awake while teams work**; New issue; Open Gremlet; Quit. | DSK-1, DSK-2 |
| **Closing is not quitting** | Closing the window leaves the app in the tray and the worker connected. The first time, a one-line notice says so. **Quit** with active runs asks: "2 runs are working on this computer. If you quit, they wait and continue when Gremlet starts again. Nothing is lost." Buttons: "Keep running" · "Quit and let them wait". | DSK-2 |
| **Native notifications** | The same events and wording as section 8, through the system's notification centre, with the reversible answer and Open as actions. An irreversible approval's action is "Review and merge", which opens the ask. | DSK-1 |
| **Links open in the app** | `gremlet://<instance>/<path>` opens the matching screen in a tab. | DSK-1 |
| **A native terminal for sign-in** | When the worker is this computer, the sign-in dialog of 6.5 hosts a local terminal and the provider's page opens in the person's own browser. | AGT-4, D36 |
| **New issue from anywhere** (proposed) | A global shortcut opens the New issue box over whatever the person is doing; it closes on send. | not in the PRD; see 16 |
| **First start** | One field: the address of the instance. Then sign-in in the system browser. A version too far from the instance's is refused with what to update. | Architecture 12.5 |

Window chrome: the tab strip sits in the title bar; the sidebar's top row leaves room for the window controls on macOS. Everything else is the web layout. The route `/desktop` in the prototype shows the tray menu, a native notification and the quit dialog.

The **CLI** is the other complete client (CMD-2). The interface helps people cross over: every dialog that changes something has "Copy as command" in its menu, which gives the equivalent `gremlet …` line, and the pairing and sign-in dialogs show their CLI form.

## 13. The phone

The phone is for deciding, following and saying one sentence. It is the same web app, installable to the home screen (WEB-4); the native apps (MOB-1) inherit this design.

- **Home is the inbox.** The app opens on Needs you. A card shows everything needed to decide; its buttons are full width, side by side, at least 44 px high.
- **Second tap for the irreversible.** "Approve" on a merge turns into "Cancel · Merge into master" in the same place; there is no dialog to dismiss by accident and no swipe to approve.
- **Following a run.** The issue is one column: conversation, status line, composer. Work blocks are collapsed by default on a phone and tool lines truncate in the middle of paths. The pane button opens Overview, Session, Changes and Context as a sheet.
- **Saying something.** The composer keeps the team chip and the send button; model, effort and worker move into the sheet. The delivery menu is the same. Dictation uses the keyboard's own microphone in M1.
- **Giving work.** New issue is a sheet with the text box first and the keyboard up; team chips scroll sideways.
- **The organization** is the chart as an indented outline: a managing team, then the teams under it behind a fold that says how many there are. The switch above it shows the same teams by project.
- **Everything else** is reachable and readable: teams, roster, context, workers, usage, settings. Long forms (the rule editor, hiring) work but are not optimised; they are single-column versions of the desktop dialogs.
- **Offline.** The last state stays readable with the banner of 4.6; a message written offline waits in the pending strip.

## 14. Designed for later

These are not M1, and the layout already has a place for each, so adding them moves nothing.

| Later | Where it goes |
| - | - |
| Queue delivery, edit a sent message (RUN-5 P1, RUN-15) | The delivery menu and the pending strip; the receipt line gains "edited" with the earlier version one click away. |
| Comment-level controls: mute, aside (ISS-3 P1) | The first chip of the composer, next to "Note for people". |
| Run panel: processes, previews, terminal (RUN-12), inline diff comments (RUN-13) | New tabs of the context pane; Changes gains a comment gutter. |
| Team digest and the organization digest (TEAM-12) | The top of the team's Chat tab and of the inbox. |
| Pins, folders, bulk actions, saved views (ISS-2 P1) | The filter row of Issues; pinned issues above the Teams section of the sidebar. |
| Goals, routines, Drive (WEB-3) | New entries in the sidebar's first group and new tabs on a team. |
| An editor for template trees | Settings → Team templates: the tree on the right becomes editable in place. Add a branch from an existing template, set its range, nest a tree under a tree. M1 only picks and hires. |
| Pan and zoom on the chart, moving a team by dragging | The chart's own canvas. M1 folds branches and falls back to the outline. |
| Per-event wake policy (RUN-2 P1) | A table in team settings, with the personal override under You. |
| Plugins (section 8.20 of the PRD) | Settings → Plugins for the organization, a Plugins block on project and team settings. The **install review** is a dialog with the anatomy of the hire review: what the plugin adds (its skills, its MCP servers and the commands they start, the environment variables and headers they set, the endpoints they reach), a field for each credential the installer has to bind to a secret or to the connection's own sign-in, what was ignored and why, the D34 statement in the words for this kind of worker, and the button "Install for Core team". An update that adds a server, an environment variable or header, a credential binding or an endpoint arrives as an Approval ask with the difference. The effective context names the plugin and its pinned version as a rule's source. |
| Sharing a personal worker (WRK-20 P1) | The worker page's "Who may run here", with the owner's approve / deny / always allow as an ask. |
| Several instances in one client (CLI-2) | The organization switcher at the top of the sidebar. |

## 15. Design decisions made here

Calls made in this document that are not dictated by the PRD. Each can be reversed without touching the others.

| # | Decision | Why |
| - | - | - |
| 1 | The issue view and the team chat are one component; "chat" is a team's current issue with its queue beside it. | TEAM-14 says they are the same conversation; two components would drift. |
| 2 | Work is collapsed to one line per stretch, with subagents as cards inside it. | A run has hundreds of steps; the reader wants what was said and what came out. |
| 3 | A message enters the conversation when the team reads it, and waits in the pending strip until then. | It makes "has it heard me?" visible, and gives cancel and edit a place. |
| 4 | The send button is labelled with the delivery (Steer / Interrupt / Send). | The consequence of pressing it differs; the label is the cheapest warning. |
| 5 | Team, harness with model and effort, and worker are chips in the composer. | They answer who will read this, with what, where, at the moment it matters. |
| 6 | The context pane has four tabs: Overview, Session, Changes, Context. | Result, record, diff, instructions: the four things asked about a run. |
| 7 | The inbox has three tabs: Needs you, Waiting on others, Updates. | Only the first interrupts; the second answers "why is my work stuck"; the third is optional reading. |
| 8 | Reversible answers apply at once with a 5-second Undo; irreversible ones need a second press on the same button, never a dialog and never a gesture. | Speed for the common case, friction exactly where a mistake is permanent. |
| 9 | People are round, gremlins are square; a team is shown by its lead. | One glance tells who is speaking. |
| 10 | Gremlin avatars are generated from the name: a 12 by 12 mirrored pixel grid in one of ten hues, with two moods (awake, asleep). | Every agent gets a face with no artwork to commission; names stay recognisable at 16 px. |
| 11 | An open-tabs strip inside the app. | Following several issues is the normal case; it is on in the desktop app and optional on the web. |
| 12 | The sidebar is a tree: projects, and each project's teams under it. A project has a page of its own with its teams, issues, context and settings. | The owner decided that a team belongs to one project. The navigation shows that containment instead of two parallel lists. |
| 13 | Accounts and limits live under "You", and appear read-only wherever they affect work. | They are personal (AGT-17); showing them in place stops surprises. |
| 14 | Limits and worker figures always carry when they were last seen. | The platform observes them; it does not own them. |
| 15 | Cost on a subscription is labelled Estimate everywhere, including in budgets. | It is not money spent. |
| 16 | Onboarding is a five-step checklist in the normal shell, not a wizard that hides the app. | Each step is a real screen the person will use again. |
| 17 | Reasoning summaries are one line ("thought for 8s") and open on demand. | They are long, and rarely what the reader came for. |
| 18 | Quiet hours for push. | Asks at night are the cost of running agents; the person should set the price. |
| 19 | Roster, rule and setting changes apply from the next run, and the interface says so each time. | A run should not change its instructions in the middle. |
| 20 | Single-key shortcuts for approve and deny select the button; an irreversible approval still needs its second press. | Keyboard speed without blind merges. |
| 21 | An issue keeps its project as its own field, and only that project's teams can be given it. | An issue can wait in the backlog with no team, or be assigned to a person, so the project cannot be read from the team. |
| 22 | A team's address is `/team/<id>`, not nested under its project. | Links in comments and notifications should not depend on a project's key prefix. |
| 23 | Hiring copies a template. A template change does not reach the teams hired from it. | A working team should not change because someone edited a library entry. |
| 24 | Budgets, approvals and visibility nest: organization, project, team. Each level can only be smaller or stricter than the one above. | With teams inside projects the three scopes form one chain, which the interface can state in a sentence. |
| 25 | A project cannot be skipped in the first-run checklist, and "Add a project" picks its staffing in the same dialog. | A team cannot work without a project, and a project does nothing without a team. |
| 26 | The organization chart is the primary map, and the sidebar stays a list of projects with their teams in reporting order. | The chart answers "who answers to whom" and is looked at now and then. The sidebar answers "what is happening in my work" all day, and work is by project. |
| 27 | A chart node shows what the team is doing: its status sentence, current issue, roster and project. A branch folds into a count of teams, asks and open issues. | A chart of names is read once. A chart of work is worth opening, and folding keeps a large organization on one screen. |
| 28 | Staffing is set on the managing team: a mode and a range per kind of team under it. The project's budget is the ceiling in money. | The grant is the managing team's, and one managing team can staff several projects. A second number of teams on the project would be a second place to keep the same limit. |
| 29 | A team hired on demand is an ordinary team with a mark, a banner that says who hired it and why, and "Keep this team". Dismissed teams stay listed on their project with "Hire again". | Teams that appear and vanish by themselves need a visible reason and a record, or the list stops being trusted. |
| 30 | At the top of a range the managing team raises one ask per team. Approving hires that team and does not move the range. | Raising a limit is a different decision from making one exception, and it has its own place (Staffing). |
| 31 | One dialog hires a team and a tree. Its right side always shows what will be created before anything is. The same picture is in the template browser and in "Add a project". | A person should never learn what a template contains by hiring it. |
| 32 | In M1 a template tree is one managing team with templates under it, composed by reference. Hiring a tree is in M1; editing deeper trees is not. | Picking and hiring is what a new organization needs on day one. |
| 33 | A theme is token values and nothing else: colours for light and dark, the corner radius, four font stacks and the case of section labels. It never changes layout, components or words. | With many themes, anything a theme could restyle would have to be designed and tested once per theme. Values can be checked by a program; layouts cannot. |
| 34 | The three proposed directions became themes in that form. Ledger and Machine room keep their colours, type and corners and lose the layout changes they had as directions ([themes.md](themes.md)). | The alternative is two themes that are maintained by hand on every new screen. |
| 35 | Mode and theme are two controls, and every theme has a light and a dark mode. | A person who follows the device's light and dark should not lose that by picking a look. |
| 36 | A theme applies the moment its card is chosen, with no Save. | It is reversible by choosing another, and a look can only be judged by looking. |
| 37 | Status colours belong to the theme but their meaning does not. The accent is never red or amber, and a theme whose accent is near a status colour moves that status. | Status is the one place where colour carries meaning, and it must survive every theme. |

## 16. Open product questions

Places where the design needed something the PRD (v1.3) does not say, or says differently. Nothing here was decided by this document; the prototype shows the proposal in each case.

| # | Question | What the PRD says | What the design proposes |
| - | - | - | - |
| 1 | Which visual direction? | 7.1 leaves the identity open. | Answered by the owner on 2026-12-01: not one direction but many themes that a person switches between. Twelve are built in ([themes.md](themes.md)); the three directions are among them. What is left of the question is number 18. |
| 2 | Is there an assistant called Gremlet? | 7.1: "The default assistant a new user first talks to is called Gremlet." | Before a worker and an account exist nothing can answer, so first run is a checklist. Either the first Management team's lead is named Gremlet by default, or the sentence in 7.1 goes. |
| 3 | Can a team's harness be changed after hiring? | D50 says rules and memory "survive a change of harness"; no requirement describes the change. | Not offered in M1. If wanted: allowed while the team has no active run, with open issues continuing in new sessions seeded from their conversations (as D32), stated in the dialog. |
| 4 | Where does a company-wide team live? | The owner decided on 2026-12-01 that a team belongs to one project. The PRD (v1.3) still describes teams beside projects: TEAM-1 gives a team a "default project". | Teams form a tree, and a team works in its parent's project unless it has its own. So a company-wide managing team lives in a project of its own with no repository (NCW-1) and sits above the teams of the other projects. A small organization can keep its managing team in its one project, as the sample data does. |
| 5 | Should a budget in currency pause work when the cost is an estimate? | GOV-1 allows currency "where cost is reported"; a subscription reports none. | Yes, labelled "Estimated cost"; or make estimated-cost budgets alert-only. |
| 6 | Waiting on others, and Updates. | NTF-1 defines the inbox as what needs the member. | Two more tabs built on the same read state; Updates covers issues the member is responsible for until following (P1) exists. |
| 7 | Nudge. | Not in the PRD. | A button on an ask that waits on another member; it mentions them, once per hour at most. |
| 8 | Quiet hours. | NTF-2 has rules by event type, not by time. | A personal setting; asks still land in the inbox. |
| 9 | A global shortcut for New issue in the desktop app. | DSK-1 lists notifications, tray, deep links. | Section 12; P1 is fine. |
| 10 | Keep awake, and drain, as tray controls. | WRK-20 puts keep-awake in worker settings (P1); architecture 12.5 has pause in the tray. | Both in the tray and on the worker page; keep-awake can wait for P1. |
| 11 | Queue in the delivery menu. | RUN-5: queue is P1. | The prototype shows it; M1 ships Steer and Interrupt, and the menu gains Queue later. |
| 12 | Status art. | 7.1 lists working, waiting, sleeping, stuck. | The generated avatars have awake and asleep; "stuck" and larger illustrations for empty states are not drawn yet. |
| 13 | "Copy as command". | CMD-2 makes every operation a command; nothing asks the interface to show it. | A menu item on dialogs; cheap once commands are generated. |
| 14 | May a team create an issue in another project? | TEAM-5: teams work with each other through the tracker. Projects are not mentioned. | Yes, within what the creating team may see. The issue belongs to the receiving project and gets its key. Not drawn. |
| 15 | Can a team be moved to another project? | Not in the PRD. | Not offered. Save the team as a template and hire it there; its memory does not travel (ORG-2). |
| 16 | Should a template change be offered to the teams hired from it? | ORG-2 describes export and import, not a link between a template and its teams. | No link in M1: hiring is a copy. Later, an ask on each team that shows the difference. |
| 17 | When an issue moves to another project, does its key change? | ISS-1: the key is the project prefix and a number, and keeps working after the issue is archived. | It gets a new key, and the old one keeps resolving. Not drawn. |
| 18 | Which theme does a new member start with? | CLI-3 has light and dark themes (P1) and nothing about more. | Soot, in the mode of the device. It is also what the public site and screenshots show. |
| 19 | Can a member make a theme of their own? | Not in the PRD. | Not drawn. The rule that completes a theme from a few colours and holds its contrast ([themes.md](themes.md)) is what such an editor would stand on: pick the page, the text and the accent, see the result, save it under a name. |
| 20 | Can an organization set the theme its members start with, or add its own? | Not in the PRD. | Not drawn. The theme stays personal; an organization default would only change the answer to 18 for that organization. |
| 21 | Does the theme follow a person to their other devices? | Architecture 12.1 keeps the choice of light or dark on the device. | Kept on the device, like the mode, until members have synced preferences. A phone and a desk screen may want different themes anyway. |
| 22 | Do code and diffs take their highlighting colours from the theme? | Not in the PRD. | Diff colours already do (`diff-add`, `diff-del`). Syntax highlighting is not designed; it needs a small set of code tokens per theme. |

## 17. Assumptions about staffing and the team tree

On 2026-12-01 the owner decided that a managing team may hire teams by itself within a limit, and that teams and templates are hierarchical. The decisions left the points below open, and the design had to assume something to draw a screen. The assumptions were then compared with the PRD draft that carries the two decisions. The Status column says where each stands:

- **Settled**: the PRD draft says the same, or adopts what is drawn here.
- **Corrected**: an existing rule of the PRD decides the point differently, and the design was changed to follow it. The row gives the corrected reading.
- **With the owner**: the PRD draft and the design differ, or the draft is silent, and the owner decides. The design stays as drawn until he does.

| # | The decisions do not say | The design shows | Where it shows | Status |
| - | - | - | - | - |
| 1 | Where the limit on the number of teams is set: on the project, or on each branch of the tree. | On the managing team, as a range per kind of team under it (standing, and up to). Each range names the project its teams are hired into. There is no separate "most teams" number on the project. | Team settings → Staffing; the line on the project's Teams tab | Settled |
| 2 | What the ceiling in money is. | The project's budget. A hired team's budget comes from inside it; when it does not fit, the hire becomes an ask. No separate staffing budget. | Staffing → Budget; the ask's Budget line | With the owner. The draft has a ceiling on the managing team's subtree. |
| 3 | Whether the hiring mode belongs to the project or to the managing team. | To the managing team. A managing team that staffs two projects has one mode. | Staffing → Mode; Add a project → Staffing | With the owner. The draft puts the mode on the project. |
| 4 | Who is responsible for a team hired on demand, and who pays for its runs. | The member responsible for the managing team becomes responsible for the hired team. Its runs are paid like any run, by the member responsible for the issue, which for delegated work is whoever is responsible for the parent issue. The ask's Pays line names that person. | Staffing → Hired teams run on; the ask's Pays line | Corrected. The first drawing said hiring spends the limits of the managing team's responsible member. |
| 5 | Which worker such a team runs on, and what happens when none is free. | The project's default pool unless staffing names another. A busy worker is ordinary queueing: the hire goes ahead and its run waits. The hire becomes an ask only when the team could never run, because the pool has no worker or no signed-in account. | Staffing → Hired teams run on; the ask's Runs on line | Corrected. The first drawing asked whenever no slot was free. |
| 6 | When a team hired on demand is dismissed, and what is kept. | After a set time with no open issue (a day by default), never below the standing number. Its issues, conversations, sessions and memory are kept, and "Hire again" restores the team with them. | Staffing → Dismissal; the banner; Dismissed on the project | With the owner. The draft dismisses only by hand; keeping and restoring match. |
| 7 | Whether a person can keep a team that was hired on demand. | Yes: "Keep this team" makes it a standing team and raises the standing number by one. | The banner on the team page | With the owner. The draft is silent. |
| 8 | What approving an ask at the limit does to the limit. | Nothing. It hires that one team. The range is changed only in Staffing. | The ask's Limit and Afterwards lines | Settled |
| 9 | Who receives the ask. | The member responsible for the issue the ask is raised on, as for every ask. An admin can always answer. Others see it disabled with the reason. | Inbox | Corrected. The first drawing sent it to the managing team's responsible member by a rule of its own. |
| 10 | What the Proposes mode asks for. | Every hire, with the same card, also inside the range. | Staffing → Mode | Settled |
| 11 | Who is at the top of the tree. | People. A team with no team above it reports to the member responsible for it, and the chart draws that member above it. | The chart | Settled |
| 12 | How a team gets its project in a tree. | It has a project of its own or works in its parent's. A top team has its own. A range can name another existing project than the managing team's (Writing teams of Management are hired into Launch). | The chart's project chip and "in Gremlet"; Staffing ranges | Settled. The PRD will let a person set a branch's project to an existing one. |
| 13 | What a managing team may hire. | Only the kinds of team its ranges name, and only under itself. A person can hire any template anywhere. | Staffing; the hire dialog's Reports to | Settled |
| 14 | Whether the team a new team reports to can be changed later. | Shown in the team's settings; changing it is not drawn. | Team settings → Reports to | Settled. The PRD allows the change and refuses a cycle; the screen for it is still to draw. |
| 15 | How deep a template tree is, and how it is edited. | Any depth in the data, by reference. The M1 interface shows a tree and hires it; composing is limited to one managing team with templates under it, and an editor for deeper trees comes later. | Settings → Team templates | Settled |
| 16 | What hiring a tree creates at once. | The managing team and the standing number of each kind under it, all in the chosen project, with the mode chosen in the dialog. The rest are hired on demand. | Hire and Add a project → This hires | Settled. Where the mode lives follows row 3. |
| 17 | What a team hired on demand is called. | The name of the kind with the next number ("Core team 2"); a person can rename it. | Sidebar, chart | Settled |
| 18 | Whether an ask to hire has a third answer besides Approve and Deny. | No. A typed reply with either answer says what to change, and the managing team may ask again. | The ask card | Settled |
| 19 | Whether the sidebar should follow the tree instead of projects. | It stays by project, with teams in reporting order inside each project. | Sidebar; decision 26 in section 15 | Settled |

Two earlier calls of this document are judged together with these. An issue keeps its project as its own field, and only that project's teams can be given it (decision 21): with the owner, because the PRD draft lets an issue move to a team of another project with a new key. A managing team needs no project of its own unless it stands above several projects (question 4 in section 16): settled, the PRD says the same.
