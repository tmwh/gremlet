# Gremlet UX design

| | |
| - | - |
| Status | Proposed. The interaction design is this document's. The look is a choice each person makes: Gremlet has many themes (the owner's decision of 2026-12-01, see [themes.md](themes.md)), and everything here is drawn in the default one. |
| Covers | Every P0 surface of PRD section 8.13 on web, desktop and phone, and the P1 pieces that shape the P0 layout. |
| Built on | PRD v1.8 (D1 to D71) and architecture sections 4.2, 7.7, 11, 12, 12.4, 12.5 and 20. The PRD now carries what the owner decided on 2026-12-01: teams inside projects (D58), the team tree and staffing (D59), the hiring policy and hire requests (D60), the workspace policy and repository access (D61), his answers to every open call (D62), the guards that keep work from getting stuck (D63) and many themes (D64). D65 moved the board view of Issues to P1; it stays drawn. |
| Prototype | [prototype/index.html](prototype/index.html): one self-contained file, open it in a browser. Built by `node docs/design/build.mjs` from [prototype/src](prototype/src). |
| For engineers | [handoff.md](handoff.md): token changes, missing components, build order for M1. |

This document says how Gremlet behaves in front of a person. Where it names a requirement (ISS-3, RUN-5) it means the row of that name in the PRD. Where it says "the prototype" it means the file above; every screen named here has a route in it, listed in section 5.

Nothing here changes the product, with one exception that is the owner's. On 2026-12-01 he decided that teams live inside projects and are hired from templates, that a managing team may hire teams by itself within limits, and that teams and templates are hierarchical. The PRD has carried those decisions since v1.4, and this document follows it. Section 16 lists the places where the design needed something the PRD does not say, or says differently. Section 17 lists what the design had to assume where the PRD is silent, and where each assumption stands now. Both are for the owner.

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
| Template | A team without a project: a lead, a roster, the rules the team owns, and later its routines. Or a tree of them: a managing team with the kinds of team it has under it and how many of each. Belongs to the organization. Hiring copies it into a project. | Preset, blueprint |
| Managing team | A team with teams under it. It gives them work as issues and, when a person allows it, hires more of them. "Management" is the built-in one. | Orchestrator, supervisor |
| Staffing | What a managing team may hire by itself: a mode, and for each kind of team under it a range (how many always stand, and up to how many). Set by a person. | Scaling, autoscaling |
| On demand | The mark of a team that a managing team hired by itself. It is an ordinary team, and it is dismissed after a set time with no open issue. | Temporary, ephemeral |
| Hiring policy | The limits on what managing teams may hire by themselves. People set it for the organization and can narrow it for a project and for a managing team. | Quota, guardrails |
| Hire request | The record of one hire by a managing team, with a number (H-7) and a state: draft, waiting for a person, waiting for a worker, ready, denied, refused, failed or withdrawn. Inside the limits it is ready at once and nobody is asked. | Ticket, proposal |
| Carve | To set aside a part of a managing team's budget for a team under it. It returns when that team is dismissed. | Allocate, reserve |
| Repository access | What a team may do with its project's repository: write; read (it builds and tests and changes nothing); or none (no checkout). | Role, permission level |
| Checkout | A working tree of the repository on a worker. By default each issue has its own. Where the repository is too large for that, a project's writing teams take turns on one, or use the one a member already has. | Clone, sandbox |
| Parked | Said of an issue whose workspace was saved and removed to make room. It comes back at the issue's next run. | Evicted, archived |
| Held | Stopped by a guard or by a missing resource, with a named cause, until a person or an event releases it. | Frozen, blocked |
| Theme | A named look that a person picks for themself: colours, type and the shape of corners. Nothing else differs between themes. | Skin, direction |
| Mode | Light or dark, or System to follow the device. Chosen apart from the theme; every theme has both. | Theme (for light and dark) |
| Gremlin | Any single agent: a lead or a subagent. Has a name, a role and a generated square pixel avatar. Used where one agent is meant ("Fizz is running tests"). | Used for a team |
| Run | One stretch of work by a team on an issue, from a trigger to an outcome. Numbered per issue ("Run 3"). | Session, job, task |
| Session | The harness's memory of an issue. Persists across runs. A person meets the word only when it matters: when it is saved, moved, or could not be resumed. | Conversation |
| Worker | A machine that runs teams. "mira-mbp", "atlas". Personal (one member's computer) or the organization's. | Device, node, runner |
| Account | A worker's subscription login for a harness, the one at the harness's standard location on that machine (D70), or the organization's API key for it (D67). Shown as "atlas · Claude Max" or "Organization · Anthropic API key". "Account" is the label a person sees. In running text, "credential" names what paid for a run when it may be either, a worker's login or an organization key. | Connection |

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
│   └─ Worker               harnesses and their logins, load, what runs here
├─ Usage and budgets
└─ Settings                 You: appearance, notifications; Organization: API keys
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
- **Workers, their logins, API keys and people belong to the organization**, not to a project: one laptop or one subscription serves teams of several projects.
- **Logins belong to workers and API keys to the organization** (D67), so logins live on the worker's page and keys in the organization's settings, and limits are surfaced, read-only, wherever they affect work: the issue's context pane, the team card, the worker page, Usage.

### 3.2 Addresses

Every state a person might want to return to or send to someone has a URL. The prototype uses the same shape after `#`.

| Address | Opens |
| - | - |
| `/inbox`, `/inbox?tab=others` | Inbox, on a tab |
| `/issues`, `/issues?team=core&view=board` | Issues, filtered, as list or board |
| `/issue/GRM-142`, `/issue/GRM-142?pane=changes`, `…#event-<id>` | An issue, a pane of it, a moment in its conversation |
| `/org` | The organization chart |
| `/projects`, `/project/GRM`, `/project/GRM/issues`, `/project/GRM/context`, `/project/GRM/workspace`, `/project/GRM/settings` | The same teams by project; a project and its tabs |
| `/team/core`, `/team/core/roster`, `/team/core/context` | A team and its tabs. The address does not contain the project, so a link to a team does not depend on a key prefix. |
| `/workers`, `/worker/atlas` | Workers |
| `/usage`, `/settings/api-keys`, `/settings/hiring`, `/settings/guards` | Usage; a settings section |
| `/team/mgmt/settings?dialog=hire-request&arg=H-7` | A hire request by its number, over the page it was opened from |

Issue keys are a project prefix and a number (GRM-142). The key is what people say, type in the palette, paste in commits and see in notifications. A dialog that represents a place in a flow (new issue, hire, pair, sign in) is addressable too, so a notification or the CLI can deep-link into it.

### 3.3 The shell on web and desktop (1024 px and wider)

Three regions, left to right:

| Region | Width | Holds |
| - | - | - |
| Sidebar | 248 px, collapsible to hidden with `⌘B` | Organization switcher, search, new issue. Inbox (with the count of what needs me), Issues, Organization (the chart), Drive (6.12). Then **Projects** as a tree. Each project is a row (repository or folder icon, name, open issues, a button that hires a team into it) that opens the project and can be folded. Under it are its **teams** in reporting order, a team indented under the team it reports to, each as a row: lead avatar, name, one status line, time of last change. A team hired on demand has a small bolt after its name. The heading opens the page of all projects and carries "Add a project". At the bottom: Workers (count online), Usage and budgets, Settings, me. |
| Main | fluid, content column capped at 820 px for conversation and 920 px for pages | A strip of open tabs, then the view: a 44 px header (title, status, primary action) and the body. |
| Context pane | 400 px, toggled with `⌘\` | Only on an issue. Overview, Session, Changes, Context. |

The sidebar's team rows are the product's heartbeat: without opening anything a person sees which teams work, which wait and on what, and which are stuck. The row's status line is the same sentence the issue shows above its composer, shortened.

**Tabs.** The strip above the view holds what the person has opened: issues, teams, pages. It is a browser's tab strip inside the app, so that following three issues at once does not need three windows. Tabs are per client, restored on launch, closed with `⌘W`, and an issue tab shows that issue's live status icon. Opening something from the sidebar reuses the current tab; `⌘`-click opens a new one. On the web the strip is optional (Settings → Appearance) because the browser already has tabs; in the desktop app it is on.

### 3.4 The shell on a phone (under 760 px)

- The sidebar becomes a bottom bar: **Inbox** (with the count), **Issues**, **Organization** (the chart as an outline, with a switch to the same teams by project), **Workers**, **More**, in the web client's three groups under the person's name: *Workspace* (Projects, Drive, Usage, Notifications, Accounts with "Harness sign-ins and API keys, in Settings", Settings); *All teams* (Pause all teams, or for a member "Only owners and admins can pause every team at once."); *This device* (Install the app, Push notifications, Theme, Sign out). Install the app says one of five things: "Installed on this device.", "Opens on its own, like any app on this device." with **Install**, "In Safari, tap Share, then Add to Home Screen.", "Installing needs HTTPS with a certificate this device trusts.", or "Use your browser’s menu: Install app, or Add to Home Screen." Sign out reads "Signing out…" while it works and "Could not sign out. Try again." when it fails.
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

**A hold is a status with a named cause.** The holds of sections 6.10 and 6.11 add no status and no colour. Work that waits for something that clears by itself is *Waiting*, with the cause in the word: "Waiting for the checkout", "Holding triggers". Work that a person must release is drawn as paused: "Held: no progress", "Held: no disk space", "Cannot start". A run that the platform can no longer account for is drawn as failed: "Needs recovery". Each keeps the rule above: one word, then the sentence that names the cause and what clears it.

**"Needs you" is also a flag.** An issue that waits on CI can at the same moment hold an open question; a team that has moved on to its next issue can still have an ask outstanding on the previous one. So besides the issue status, *needs you* is shown as an amber diamond on anything that has an open ask for the viewer: the issue row, the team row, the tab, the app icon. The inbox count is the number of open asks addressed to me. The flag clears when the ask is answered or withdrawn.

### 4.2 The status line

Above every composer there is one line: status icon, status word, elapsed time or cause, and the one action that makes sense now.

| State | Line | Action |
| - | - | - |
| Working | "Working 4m 12s · Fizz is running `cargo nextest`" | Stop |
| Needs you | "Needs you · Approve the merge of gremlet#31 into master" | Show (scrolls to the ask) |
| Stopped | "Stopped by you · Held until you resume" | Resume |
| Worker offline | "Worker offline · mira-mbp has not answered since 14:03. The run continues if it comes back." | Move issue |
| Moving | "Moving to atlas · Run 3 stopped at the end of its step and continues there." | None: it continues by itself |
| Waiting on a limit | "Waiting on a limit · atlas's Claude Max 5-hour window resets at 16:40 (seen 14:06)." | None: it starts again by itself (D67) |
| Paused by budget | "Paused by budget · Core team used 20 of 20 hours of run time this week." | Raise the limit |
| Idle | nothing; the composer's hint says what sending will do | |

The same event is also written into the conversation as a system line with the full sentence, so the history reads correctly later.

**How an issue was assigned** (ISS-17, D68). Every assignment writes a system line into the conversation that says how it was made: "Assigned to QA team by the rule *label bug → QA team*", "Assigned to Management, the intake team: no rule matched", "Sent back to intake by Development team: 'This is a documentation change'", "Assigned to Development team by Management", or "Assigned to Core team by Mira". The team field in the issue's properties carries the same origin in small type under the team's name.

### 4.3 The ask card

Every request to a person is one component with one anatomy, wherever it appears (in the conversation, in the inbox, in a notification, in the desktop tray):

1. **Who asks and what kind**: "Core team asks to merge", "Management asks", "Rivet proposes a rule change".
2. **The question as a title**, written as the decision: "Merge gremlet#31 into master".
3. **The issue** it belongs to, as a link.
4. **The facts needed to decide**, as two to four labelled lines: change size, checks, who reviewed; the draft's name and what changed; cost and what resumes.
5. **The answers as buttons.** The safe or expected answer is the primary button.

The kinds are fixed (ISS-9), so that every client draws the same cards:

| Kind | Buttons | Notes |
| - | - | - |
| Question | every option the ask carries, each a button · a free answer with Send | The options are the agent's, ten at most, and all of them are shown. Each button carries its effect on the line under it, in the agent's words: what the team will do if it is chosen. A free answer is always offered, with options or without. Number keys choose the first nine. There is no "Decide later": an ask nobody answers stays open, and its issue stays in Needs you. |
| Approval | Deny · Approve | For a gated action (GOV-3). The card says what the stored call does in a sentence, and approving runs that call once, unchanged. For a merge, a publish, a deploy, a delete, a message outside and a spend, Approve turns into "Cancel · *the action in words*" ("Merge into master") and needs the second press. A pending approval says when it expires; after that the call never runs. "Approve once" and "Save as rule" join the buttons with GOV-4 (P1). |
| Secret | a masked field · Save | States the name the value is stored under, as a secret of this issue; that the value is never shown again; and that anything a program prints enters the transcript, so the value should be scoped to the work and revocable (SEC-1). Saving has no undo. |
| Manual step | a note (optional) · Done | For something only a person can do by hand, in a terminal or in a browser: one card for both. When the ask carries a command, the command is shown in a block with Copy. Done tells the team the step was taken, and the note says what was done. |
| Raise a budget | Raise · leave paused | Only a person with rights over that budget; a team never raises its own (GOV-2). |

**A harness prompt is an approval.** When a harness stops at a prompt that its worker's rules do not cover, the run ends and the platform raises an approval on the issue. The card reads as what the agent tried to do ("Wick tried to fetch a page from docs.rs"), gives the tool and its exact input as facts, and says what approving allows: that exact call, once, the next time the agent makes it. Any other call asks again.

Three approvals carry a body of their own: a **deliverable to review** (Read or Changes · Request changes · Approve; 6.1), a **rule change** proposed by an agent (the diff of the rule text; Decline · Approve; a proposal never applies itself, CTX-13), and a **hire request** (everything the hire creates and every limit it counts against; 6.4).

Three more cards have this anatomy and are not questions from a team. The platform raises them when a guard trips: **Cannot run** for a cause below one of the member's issues, **Held: no progress**, and **Needs recovery** (6.11). Their buttons are the actions that clear the cause, and the card leaves when the cause clears, whoever cleared it.

Each button says what it will do, on the button or in the line under it. An ask names **who may answer it**: the member responsible for its issue. For everyone else the card is disabled with the reason ("Only Tomás can answer: he is responsible for this issue"). A person who may update the issue also gets **Take over this issue**, which makes them its responsible member, with what that changes on the line under it. Nobody else gets a button, and there is no nudge.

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
| Irreversible or outward (merge, publish, deploy, send a message outside, delete, spend) | The button changes into the action in words and must be pressed again; on a phone this is the "second tap". Nothing is ever confirmed by a swipe or a shortcut alone. |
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
| 1 | **Inbox** | Tabs over a list of cards; on wide screens the selected item's issue opens beside the list | Needs you · Waiting on others · Updates; rows with their read state (row 58) | empty, loading, error, offline; confirm-on-second-press; undo | NTF-1, NTF-3, ISS-9, GOV-3 | `/inbox`, `?tab=others`, `?tab=updates` |
| 2 | **Issues: list** | Filter chips (projects; then the chosen project's teams), then rows grouped by status | Key, title, the status sentence, team, age | empty, loading, error, offline | ISS-1, ISS-2, ISS-8 | `/issues` |
| 3 | **Issues: board** | Columns by status, cards with key, title, sentence, team | Same data as the list | as the list | ISS-2 (P1 since D65) | `/issues?view=board` |
| 4 | **Issue** | Header; conversation; status line and composer; context pane; the Changes view (rows 49 and 50) | Section 6.1 | live, needs you, stopped, worker offline, waiting on a limit, paused by budget, session re-seeded; waiting for the checkout, held by a full disk, holding triggers, held for no progress, needs recovery, ended without its worker (rows 36 to 42) | ISS-3, ISS-7, ISS-9, ISS-11, RUN-4, RUN-5, RUN-8, RUN-10, RUN-11 | `/issue/GRM-142`, `?run=…`, `?pane=…` |
| 5 | **New issue** | A small dialog (a sheet on a phone) | One text box, the project, one of its teams, priority, the key it will get, and where it will land in the team's queue | no team free, a project with no team, a team that cannot run (row 39) | ISS-10, ISS-4, TEAM-7, ISS-15 | `?dialog=new-issue` |
| 6 | **Command palette** | Centered list under a search field | Go to, teams, issues, actions; creates an issue from typed text | no match | CLI-3, ISS-10 | `?dialog=palette` |
| 7 | **Organization: by project** | A section per project with its teams as cards, in reporting order | Project: name, key, repository, open issues, "Hire a team". Team card: lead, purpose, roster avatars, status sentence, harness, worker, who pays, budget bar | no projects; a project with no team | WEB-2, TEAM-1, TEAM-8, AGT-15 | `/projects`, `?scenario=empty` |
| 8 | **Team: chat** | Team header; left column of the team's issues (now, up next, waiting, done); the current issue's conversation and composer | Section 6.2 | working (steers), free (first message opens an issue), paused | TEAM-14 to TEAM-17 | `/team/core`, `/team/mgmt` |
| 9 | **Team: queue** | Now · Up next (ordered) · Not holding the team | The one active issue, the queue by priority then wait, issues waiting on something. When the team cannot run, the cause comes first (6.11) and Now says what the run waits for; below them Finished runs, newest first, with each run's outcome, its issue, its note and when it ended | empty queue, the team cannot run | TEAM-7 | `/team/core/issues` |
| 10 | **Team: roster** | List of agents; editor for the selected one | Name, role and handle, what it does, disciplines, model and effort, tools; what the harness does not enforce | unsaved changes; add a subagent | TEAM-3, AGT-6, AGT-18, ORG-4 | `/team/core/roster` |
| 11 | **Team: context** | Sub-tabs: Effective context · Rules · Memory | Section 6.6 | a proposal waiting for approval; a newer version waiting for the next run | CTX-1 to CTX-17, TEAM-11 | `/team/core/context` |
| 12 | **Team: settings** | Stacked blocks | Its project; where it runs; who pays and who it answers to; budget; what it may do without asking; which of Gremlet's tools it holds; its template (hired from, save as a template, export; row 45); who it reports to, with Change, and Archive (row 48). In a project with a repository, repository access (row 38). On a managing team, Staffing comes first, with the budget below it, the hiring policy in force, its hire requests and what it may do with the teams under it (rows 29 and 32 to 34) | | TEAM-6, TEAM-9, TEAM-10, TEAM-19, TEAM-20, GOV-1, GOV-10, ORG-2 | `/team/core/settings`, `/team/mgmt/settings` |
| 13 | **Hire** | Three-step dialog: Template · Setup · Review. The first step sets the project and who the team reports to, and shows what the chosen template hires. **Blank team** is the first choice and has two steps (row 44) | Section 6.4 | one team; a tree of teams; a blank team; not signed in on the chosen worker; a template that leaves defaults to Gremlet | ORG-1, ORG-2, ORG-16, TEAM-18, TEAM-20 | `?dialog=hire&arg=GRM` |
| 14 | **Pause a team / pause all** | Confirm dialogs that list what stops and what is kept | | | TEAM-9, GOV-9, RUN-11 | `?dialog=pause`, `?dialog=stop-all` |
| 15 | **Move to another worker** | One dialog for a team or for one issue: the preflight, then the move's progress | Section 6.4 | nothing chosen; checking; a check that fails; each of the twelve causes; a cause the reader cannot clear; an offline source; a repository fetched first; a new session; a file that stays behind; a pool; waiting for a credential, fetching, cutting over, done, one issue left behind, moved from what was saved, failed, cancelled; someone who may not move | TEAM-10, WRK-12, AGT-8, D32, D67 | `/team/web?dialog=move&arg=web` and `/issue/GRM-142?dialog=move&arg=GRM-142`, with `&to=atlas`, `&pf=cred` and the other causes, `&mv=wait` and the other states (README) |
| 16 | **Workers** | Table (cards on a phone) | Name, kind and owner, isolation, state, load, harnesses, pool | empty, a worker offline, sign-in needed | WRK-4, WRK-5, WRK-9, WRK-20 | `/workers` |
| 17 | **Worker** | Tiles; harnesses and their logins; repositories and disk; running here; limits and labels | Section 6.5 | offline, draining; a login expired, unknown, or not used because the organization forbids it; a shared checkout with a team waiting; a member's existing checkout; a full disk | WRK-5, WRK-7, WRK-24, WRK-25, AGT-4, GOV-11 | `/worker/atlas` |
| 18 | **Add worker** | One dialog with two ways: a pairing code for one's own computer, an enrollment token for a shared Linux server | Section 6.5 | as a member; in the desktop app; a code nobody waits with; a lookup or a confirmation that fails; the tick not set and set; paired, online or not started; removed; a token made, copied, used, expired, revoked; the check failing; the worker added | WRK-3, WRK-20, D34 | `?dialog=pair` with `&pw=none`, `fail`, `preview` (and `&ok=1`), `confirm-fail`, `paired`, `online`, `remove-fail` or `removed`; `&as=member`; `&app=1`; `&way=token` with `&tk=fail`, `made`, `copied`, `copy-fail`, `revoke-fail`, `retry`, `used`, `expired`, `revoked`, `added` or `online` |
| 19 | **Sign a worker in to a harness** | Two-step dialog: Terms · Sign in (a terminal); for oh-my-pi the provider comes first, from a list of those it is signed in to on that worker | Section 6.5 | personal or shared worker; unofficial client warning; a login already on the machine | AGT-4, WRK-17, D28, D33, D36, D67, D70 | `?dialog=signin` |
| 20 | **Usage and budgets** | Tiles; by team; budgets; the credentials that paid | Section 6.7 | 80% reached, paused at 100%; the usage of a run not reported yet | AGT-9, AGT-19, GOV-1, GOV-2 | `/usage`, `?dialog=raise` |
| 21 | **Settings** | Section list beside a page (a list that pushes on a phone) | Section 6.8 | | NTF-2, AGT-10, GOV-3, GOV-11, IAM-2, GIT-1, GIT-9, MCP-3 | `/settings/notifications` and siblings |
| 22 | **Empty instance** | A five-step checklist in the normal shell | Section 6.9 | each step done, next or later; all done; checking what is set up; as a member | INS-2 | `/welcome` with `?wstep=2` to `6`, `?wstep=0`, `?as=member` |
| 23 | **Desktop additions** | The tray as the app has it and as designed; a native notification; what is built and what is not | Section 12 | the tray's line in each state of the worker | DSK-1, DSK-2 | `/desktop` with `?ph=offline` and the other states of row 76 |
| 24 | **More** (phone) | Three groups under the person: Workspace, All teams, This device | Projects, Drive, Usage, Notifications, Accounts, Settings; pause all teams; install the app, push, theme, sign out (section 3) | as a member; each of the five sentences of Install the app; signing out; a sign-out that fails | WEB-4 | `/more` with `?as=member`, `?inst=prompt`, `iphone`, `insecure` or `menu`, `?so=busy` or `fail` |
| 25 | **Project** | Header; tabs Teams · Issues · Context · Workspace · Settings | Section 6.4 | no team yet; paused; with and without a repository; the tree of its teams (row 47) | WEB-2, WRK-9, WRK-13, CTX-9, CTX-10, GOV-1, GOV-9, IAM-4, NCW-1 | `/project/GRM`, `/project/LCH`, `/issues`, `/context`, `/workspace`, `/settings` |
| 26 | **Add a project** | Three-step dialog: Project · Staffing · Setup | Section 6.4 | a GitHub repository or a plain remote, each a field, and no repository as the state of leaving both empty ("Documents and files, kept in the project's Drive."); the prefix's help is the rule for its characters; staffed by a tree, by one team, or by nobody yet | NCW-1, GIT-1, ORG-1 | `?dialog=project` |
| 27 | **Team templates** | A browser in Settings: the templates on the left, the selected one on the right | The tree the template hires, with the version, the project and the range on each branch; what is in it; its versions; where it is hired; Hire, Export, Import (row 35); on the organization's own trees, Change the tree (row 45) | one team; a tree; one of the organization's own; a member; an archived template | ORG-2, ORG-3, TEAM-18 | `/settings/templates`, `?tpl=dev`, `ours` or `writing` |
| 28 | **Organization: chart** | People at the top, then teams in reporting order; an outline on a phone | Per team: status sentence, current issue, roster, harness, its project (own or inherited), whether it hires, whether it was hired on demand, whether it only reads its repository, and its budget carved and used. A branch folds into a count | no teams; a folded branch | TEAM-5, TEAM-13, ORG-14, WEB-3 | `/org` |
| 29 | **Staffing** | The first block of a managing team's settings | Mode; a range per kind of team; budget; what hired teams run on; dismissal (6.4) | only people hire; proposes; hires inside the ranges; a range at its top | TEAM-18, GOV-3 | `/team/mgmt/settings` |
| 30 | **A team hired on demand** | The team page with a banner; a mark in the sidebar, on cards and in the chart; a Dismissed list on its project | Who hired it, for which issue, when it will be dismissed; Keep this team; Hire again | working; dismissed | TEAM-18 | `/team/core2`, `/project/LCH` |
| 31 | **Hire request** | One card. When it waits for a person: in the inbox and on its issue. Always: in a dialog opened from the list under the managing team's Staffing and from the banner of the team it made | Everything the hire creates, every limit it counts against, its state, its history (6.4) | draft, waiting, ready, denied, withdrawn; a revision after a reply; waiting for a worker; refused, with nine reasons; failed; nobody answered; a viewer who does not answer; the policy names who answers | ORG-15, ISS-9, GOV-3 | `/inbox`, `/issue/GRM-120`, `?dialog=hire-request&arg=H-7` (`H-6` ready, `H-8` draft, `H-5` denied, `H-9` waiting for a worker, `H-10` refused with `refusal=<reason>`, `H-11` failed, `H-4` nobody answered); `who=approver`; `as=member` |
| 32 | **Hiring policy** | One table of limits in Settings. The same table with a column per scope and "In force" on a project's settings and under a managing team's Staffing | The mode, teams on demand, levels, hires in a period, the largest budget for one hire in up to four figures, idle time, who answers | the organization; narrowed by a project; narrowed by a managing team; a value looser than the scope above; a member, who reads text | ORG-13 | `/settings/hiring`, `/project/GRM/settings`, `/team/mgmt/settings`; `pol=looser`; `as=member` |
| 33 | **Budget under a managing team** | A block under Staffing: the ceiling, one stacked bar, a table of the teams below | Used, carved, left to carve; per team what it holds and used; Change (6.4) | the project's budget as ceiling; a ceiling of its own; a team in another project | ORG-14, GOV-1 | `/team/mgmt/settings` |
| 34 | **What a managing team may do below it** | A block under Staffing, two columns | May and may not (6.4) | | TEAM-19 | `/team/mgmt/settings` |
| 35 | **Import a template** | A wide dialog: the tree on the left, everything it brings on the right | Seven lists, the last one the defaults Gremlet applies (6.4) | a file that imports; a file refused for two versions of one template and for a loop; reading; a file that cannot be read; added; changed since the preview (row 46) | ORG-16, ORG-2 | `/settings/templates?dialog=import`, `&imp=reading`, `unreadable`, `done` or `changed` |
| 36 | **Project: workspace** | Stacked blocks, then a block per worker | Checkouts, what is fetched, limits, where it differs, what applies to a team on a worker, the workers now (6.10) | no repository; a team waiting for the checkout; a full disk | WRK-22 to WRK-27 | `/project/GRM/workspace`, `?run=checkout`, `?run=disk`, `/project/LCH/workspace` |
| 37 | **The checkout queue; what holds the space** | Two small dialogs, opened from a held issue and from the worker's block | Who holds the checkout, who is next, when it is let go and what happens then; what uses the disk and what can be removed | | WRK-25, WRK-26 | `/issue/GRM-142?run=checkout&dialog=checkout`, `?run=disk&dialog=disk` |
| 38 | **Repository access** | A block in team settings; a field in the hire dialog; a chip on team cards and chart nodes; a refused step in a run | Write, read or none; one agent with less; when a change applies (6.4) | write; read; changed and waiting for the next run; a write refused | TEAM-20, WRK-27 | `/team/core/settings`, `/team/mgmt/settings`, `/issue/GRM-120` |
| 39 | **Cannot run** | One statement with one action: in New issue, at the top of an issue that has not started, in the status line, at the top of the team's queue | The cause in a sentence, the action or who can take it (6.11) | needs a person, and the viewer can clear it; needs a person, and someone else can; clears by itself | ISS-15 | `/issue/GRM-143?run=budget`, `/issue/GRM-143?run=container`, `/issue/GRM-142?run=provider`, `/team/core/issues?run=budget`, `/issues?run=worker-offline&dialog=new-issue`, `/issue/GRM-145` |
| 40 | **Stuck below** | A card on the issue that waits, and one card in the inbox per cause | The cause, the issue it comes from, what else waits, who can clear it, the action (6.11) | needs a person (a card); clears by itself (a notice, no card) | TEAM-21 | `/issue/GRM-120?run=budget`, `?run=limit`, `/inbox?run=budget` |
| 41 | **Held: no progress; holding triggers** | A card on the issue and in the inbox; for the cap, only the status line and a notice | The runs that changed nothing; resume, resume with a higher count, stop. For the cap: what is kept and until when (6.11) | | RUN-16 | `/issue/GRM-142?run=noprogress`, `?run=capped`, `/inbox?run=noprogress` |
| 42 | **Needs recovery; end a run now** | A card on the issue and in the inbox, a mark in issue lists, an alert dialog | The state the run is stuck in and since when; what ending gives up and keeps; afterwards, the work the old run left (6.11) | needs recovery; ended; the worker back with unsaved work and late usage | RUN-17, AGT-19 | `/issue/GRM-142?run=recovery`, `?dialog=end-run`, `?run=ended`, `/issues?run=recovery` |
| 43 | **Run guards** | A settings section | The five values for the organization; narrower values for a team; what is always there (6.11) | | RUN-16, RUN-17, AGT-19 | `/settings/guards` |
| 44 | **Hire: a blank team** | The hire dialog with two steps: Template · Setup | Name, what it is for, harness, repository access, the lead's name, model and effort; one line with the rest (reports to, pool, responsible, budget) and Change (6.4) | no worker with a credential for the harness; oh-my-pi with a model of another provider; a name the project has; refused; sending; a project without a repository | US-18, ORG-1, TEAM-18, TEAM-20 | `/project/GRM?dialog=hire&arg=GRM&tpl=blank`, `&step=2`, `&blank=noworker`, `omp`, `taken`, `refused` or `sending` |
| 45 | **A template's versions and child entries; save, export, archive** | Sections of the template browser; three dialogs | The version and where a template came from; child entries with pinned version, project and range; "In it"; Versions; Change the tree with its bar of unpublished changes; Save a team as a template; Export; Archive and Bring back (6.4) | built in (read-only); unpublished changes; an entry that is refused; a new version or a new template; a slug that is taken; a team hired blank; a member | ORG-2, ORG-3, US-09 | `/settings/templates?tpl=ours&edit=1`, `&bad=1`, `&as=member`; `/team/core/settings?dialog=save-template&arg=core`, `&kind=new`, `&err=slug`; `?dialog=export-template&arg=org`; `?dialog=archive-template&arg=writing` |
| 46 | **Import: after the preview** | The import dialog (row 35) | What was added and what was already here; nothing is hired (6.4) | reading; a file that cannot be read; added; changed since the preview | ORG-16 | `/settings/templates?dialog=import&imp=done` |
| 47 | **The project's tree** | An indented outline on the project's Teams tab, the same on every width | The person at the top; each team in reporting order with status, current issue, harness and marks; a row opened to its lead and agents; a menu for owners and admins; Dismissed and Archived under it (6.4) | no team; one team; a tree; a parent from another project; a folded branch; a row opened; a member | TEAM-13, US-09 | `/project/GRM`, `/project/LCH`, `?as=member`, `?tree=empty` |
| 48 | **Who a team reports to; archive a team** | A dialog of radio rows; an alert dialog with a second press | Every person and team it could report to, with what changes and what stays; what archiving does, the open issues counted (6.4) | a team under itself; the same line; a team hired on demand; teams report to it; a run is live; the second press | TEAM-13 | `/project/GRM?dialog=reports-to&arg=core`, `mgmt` or `core2`; `?dialog=archive-team&arg=web`, `mgmt` or `core`; `/team/web/settings` |
| 49 | **An edit as a diff** | Under a step of an open work block | The file, the counts, removed and added lines; folded after 24 lines (6.1) | an edit; a new file; a deleted file; a renamed file; an edit by oh-my-pi; not applied; a long edit | US-15, RUN-12 | `/issue/GRM-142`, `?edits=all` |
| 50 | **Changes** | A view of the issue beside the conversation: a strip, the commits and files on the left, the diffs on the right; two screens on a phone | Each repository's branch and whether it is pushed; which report this is; two scopes, Not committed and Committed; commits; files; a diff per file (6.1) | a run going; several reports; no run finished; no change; nothing committed; not pushed; not all pushed; two repositories; a binary file; a diff too large; a diff not kept; a team that only reads; no repository; released; loading; failed | US-15, US-16, RUN-12 | `/issue/GRM-142/changes`, `?run=needs`, `?scope=committed`, `&file=1`, `?report=1`, `?chg=none`, `clean`, `first`, `unpushed`, `partly`, `repos`, `big`, `notkept`, `readonly`, `norepo`, `released`, `loading` or `error`; `/issue/GRM-142?pane=changes` |
| 51 | **The capacity ask** | A card in Needs you, on the issue, and under the request it holds up | What is missing, three ways to clear it, Done with an optional note (6.4) | waiting; answered; asked again; a viewer who does not answer | ORG-9, ORG-15, ISS-9 | `/team/mgmt/settings?dialog=hire-request&arg=H-9`, `cap=again`, `as=member` |
| 52 | **A person hires one team** | A dialog from Hire one on a range row and from Hire again on a dismissed team | The budget to carve, the issue it is for, the request's card as a preview (6.4) | ready to hire; a limit passed; refused; nothing could run it; sending; more than one team; brings a team back | ORG-8 to ORG-12, ORG-15 | `/team/mgmt/settings?dialog=hire-one&arg=mgmt\|dev`, `h1=limit`, `refused`, `capacity`, `sending`, `tree`; `/project/LCH?dialog=hire-one&arg=mgmt\|writing\|revive` |
| 53 | **Dismiss and keep a team hired on demand** | Two alert dialogs from the team's banner | What dismissing does, what returns and what is kept; what keeping does, and that it is not undone (6.4) | can be dismissed; the team has work; a standing team is under it; teams hired on demand under it; keep; above the range, so not kept | ORG-10, TEAM-19 | `/team/core2?dialog=dismiss-team&arg=core2`, `dis=busy`, `standing`, `tree`; `/team/core2?dialog=keep-team&arg=core2`, `keep=over` |
| 54 | **A deliverable and its review** | A card in the conversation, a row in the Overview pane, a card in the inbox | The kind, title, reference, note and who submitted it; the review state; Request changes and Approve, each with its comment (6.1) | waiting, approved, changes requested, withdrawn; added by a person; a pull request, a branch, a document, a link; not here yet, not pushed, too large, not text; the form open, typed and sending; reviewed by someone else meanwhile | US-16 | `/issue/GRM-142` with `?dlv=approved`, `changes`, `withdrawn` or `person`; `?rev=approve`, `changes`, `typed`, `sending` or `moved`; `?dc=pending`, `large`, `binary` or `notpushed`; `?kind=branch` or `link`; `?dv=pr`; `?pane=overview` |
| 55 | **A document, rendered** | A view of the issue in the conversation's place; a pushed screen on a phone | The text as submitted; what changed, marked by block and by word; the source diff; the review (6.1) | new; unchanged; not here yet; too large; not text; plain text; markup shown as text; a later version; reviewing; reviewed; loading; failed | US-16 | `/issue/GRM-142/doc` with `?doc=changed` or `source`; `?docs=new`, `same`, `pending`, `large`, `binary`, `plain`, `markup`, `later`, `loading` or `error`; `?rev=` and `?dlv=` as in row 54 |
| 56 | **The pull request and documents in Changes** | A line in the strip of the Changes view and in the pane's Changes tab; a chip and a link on a document's block | The number, the state, the commit and how it stands against the report; the review state of its deliverable; Document and Read rendered (6.1) | open, merged, closed; behind the report, ahead of it; two pull requests; none | US-15, US-16 | `/issue/GRM-142/changes` with `?pr=merged`, `closed`, `behind`, `ahead`, `two` or `none`; `?scope=committed&file=7`; `/issue/GRM-142?pane=changes` |
| 57 | **Compaction: the event and the team's size** | The event in an agent's full session; a row in the team's settings | What the harness reported, and what became of the standing context; the size at which a session is compacted (6.1) | on request; no sizes; still in force; delivered with the next request; not checked yet; failed; not reported. The setting: empty, set, out of range, not available, read by a member | AGT-22, D69 | `/issue/GRM-142?agent=Rivet` with `&compact=manual`, `nosize`, `inforce`, `steer`, `unchecked`, `failed` or `unseen`; `/team/core/settings` with `?cmp=set`, `range` or `none`, `?as=member` |
| 58 | **Inbox rows and read state** | One row per notification in Needs you and in Updates; a bar of two controls over Updates | The read mark, who asks or a word for the kind, the title, the issue, an excerpt, what the row offers; Mark as read and unread; Unread only; Mark all as read (6.3) | a run that needs me, a failed run, a refused run, a budget used up; rows from the notification alone; settled while I look; a new card; more than a page; Updates with unread, all read, unread only with none, none at all | NTF-1, NTF-3 | `/inbox` with `?ntf=plain`, `settled`, `new`, `more` or `loadingmore`; `/inbox?tab=updates` with `&upd=unread`, `allread`, `caughtup` or `empty` |
| 59 | **Turning push on** | One line above the inbox's list; the first block of Settings → Notifications | The offer; the state of push in this browser, the device's name, one button (6.3, section 8) | offered; an iPhone without the app installed; off; asking; on; blocked; not available; could not turn on; ended | NTF-2, WEB-4 | `/inbox?push=offer`, `?push=iphone`; `/settings/notifications` with `?push=off`, `asking`, `blocked`, `unsupported`, `iphone`, `failed` or `ended` |
| 60 | **Notification settings** | Stacked blocks | The member's devices; what is pushed, a switch per kind in two groups; what a push shows (section 8) | no device; a device whose pushes fail; rules as the defaults and changed | NTF-2 | `/settings/notifications` with `?dev=none` or `failing`, `?rules=changed` |
| 61 | **Drive: the Drives and a folder** | A column of Drives beside the folder; on a phone a list that pushes | Which Drive; what it is and who reads it; the path, New file, Upload, Show deleted; folders and files with who wrote the current version; the names kept by Gremlet (6.12) | the organization's as an owner and as a member, a project's, a team's, mine; a folder, with deleted files, three deep; nothing written yet; loading; failed; more than 1,000 files; full, after a refusal and with a meter; a file whose version replaced a newer one; offline | DRV-1, WEB-3 | `/drive`, `/drive/organization`, `/drive/project/GRM`, `/drive/team/core`, `/drive/member` with `?dir=reports/`, `&del=1`, `?as=member`, `?drv=empty`, `loading`, `error`, `many`, `full`, `meter` or `replaced`, `?scenario=offline` |
| 62 | **Drive: a file** | The file in the folder's place; on a phone its own screen with a bar of actions | Name, version, size, who wrote it; Edit, History, Download, Replace with a file, Delete; the text rendered or as written (6.12) | Markdown as a document and as source; other text; not text; too large to show; an earlier version; changed while open; a version that replaced a newer one; deleted; loading; failed; no such file; as a member who cannot write; Delete while the Drive is full | DRV-1 | `/drive/project/GRM?f=reports/plan.md` with `&dview=source`, `&v=2`, `&drv=newer`, `replaced`, `loading`, `error`; `?f=reports/costs.csv`, `research/session-dump.log`, `reports/old-plan.md`, `reports/plam.md`; `/drive/organization?f=brand/logo.png`; `&drv=full&dialog=drive-delete` |
| 63 | **Drive: history** | A column beside the file; on a phone its own screen | Every version, who wrote it, when, its size, what it came from; View and Restore (6.12) | versions with a restore among them; a version that replaced a newer one; more than 50; a restore refused because the Drive is full; a deleted file; as a member who cannot write; an earlier version open beside it | DRV-1 | `/drive/project/GRM?f=reports/plan.md&hist=1` with `&drv=replaced`, `older` or `nofit`, `&v=2`; `?f=reports/old-plan.md&hist=1`; `/drive/organization?f=handbook/how-we-work.md&hist=1&as=member` |
| 64 | **Drive: writing** | The field in the file's place; on a phone the whole screen with Save in its header | Edit, New file with its path, Upload and Replace with a file (6.12) | editing; saving; someone wrote meanwhile; deleted meanwhile; the Drive is full; no longer allowed; a new file; a path that is not allowed; a kept name; a path that exists; empty; a file chosen; a file too large; replacing; leaving with unsaved text | DRV-1 | `?f=reports/plan.md&ed=edit` with `&drv=saving`, `conflict`, `gone`, `nofit` or `readonly`, `&dialog=drive-leave`; `?dir=reports/&ed=new` with `&drv=badpath`, `reserved`, `exists` or `zero`; `?dir=reports/&ed=upload` with `&drv=big`; `?f=reports/costs.csv&ed=upload` |
| 65 | **Sign in** | One card outside the shell | Email, password (6.13) | checking the session; wrong email or password; too many attempts; the instance does not answer; inside the desktop app | IAM-1 | `/sign-in` with `?st=wrong`, `many`, `checking`, `offline` or `desk` |
| 66 | **First-run setup** | One card outside the shell, in three groups | The setup code; the organization's name, slug and key prefix; the administrator (6.13) | a field refused; the code refused; already set up | INS-2 | `/setup` with `?st=ok`, `fields`, `code` or `done` |
| 67 | **Accept an invitation** | One card outside the shell | Who invited, the role, until when; email, name, password (6.13) | a link for anyone; for one address; the email has an account; another address; a link that no longer works; already a member; inside the desktop app | IAM-2 | `/invite` with `?st=bound`, `existing`, `other`, `gone`, `member` or `desk` |
| 68 | **Members and invitations** | Four blocks in Settings; four dialogs | The people with their roles and, for owners and admins, their email; the people who are deactivated; Invite by link; pending invitations; Deactivate, what is left to hand over, Reactivate, a reset-password link (6.13) | as an owner, an admin and a member; nobody deactivated; deactivating someone with responsibilities and with none, while they are read and when they cannot be read; refused for the last owner; deactivated, with what is left; reactivating; a reset link asked for, made and refused; a link just made; an invitation refused; a role change refused; no pending invitation | IAM-2 | `/settings/members` with `?as=admin` or `member`, `&inv=made` or `fail`, `&role=fail`, `&pend=0`, `&dm=0`; `?dialog=member-deactivate&arg=tomas` with `&dx=none`, `loading`, `readfail`, `fail`, `last` or `done`; `?dialog=member-duties&arg=noor`; `?dialog=member-reactivate&arg=noor` with `&dx=fail`; `?dialog=reset-link&arg=wen` with `&rl=made`, `other` or `fail` |
| 69 | **Who can see a project or a team** | A block in the project's and the team's Settings; two dialogs; a mark on headers, the sidebar and Organization | Everyone or only people given access; who has access and who gave it; give and remove (6.13) | open; private; as a member; a team in a private project; access to a team without its project; making it private, with a responsible member; giving access | IAM-4 | `/project/GRM/settings?vis=private`, `/team/web/settings?tvis=private` with `&vis=private`, `&as=member`; `?dialog=make-private&arg=project:GRM` with `&resp=1`, `&arg=team:web`; `?dialog=give-access&arg=project:GRM` |
| 70 | **Nothing here that you can see** | An empty state in the shell | One sentence for a thing that is missing or private (6.13) | | IAM-4 | `/nothing` |
| 71 | **Secrets** | A block per scope: two in Settings, one in a project's Settings, one at the foot of an issue's Overview; three dialogs | Names, when each was updated and last used; Add, Replace, Delete (6.8) | as a member; empty; loading; could not load; a name refused; a value refused; could not save; could not delete | SEC-1 | `/settings/secrets` with `?as=member`, `&sec=empty`, `loading` or `error`; `?dialog=secret-add&arg=member` with `&sx=name`, `value` or `fail`; `?dialog=secret-replace&arg=organization/DATABASE_URL`; `?dialog=secret-delete&arg=member/NPM_TOKEN`; `/project/GRM/settings`; `/issue/GRM-142?pane=overview` |
| 72 | **GitHub** | Two blocks in Settings: the App, its installations | The App's name and whose it is; who installed it, on which repositories, since when, and its state (6.8) | no App yet; the App just created; an installation connected, requested, suspended; eight refusals; an instance not set up for GitHub, or without its public address; as a member | GIT-1 | `/settings/github` with `?gh=none`, `created`, `connected`, `requested`, `suspended`, `error`, `other`, `account`, `link`, `exists`, `noinst`, `refused`, `nostart`, `unconfigured` or `address`, `&as=member` |
| 73 | **Usage by model; model prices; a new budget** | A table and a block on Usage; a dialog | Per model what it used; what each model costs and from when; the four things a budget is (6.7) | no prices; reports without a price; nothing used; no budgets; as a member; a cost budget while no prices are set; a budget for the organization | AGT-9, GOV-1, GOV-2 | `/usage` with `?price=none`, `?unpriced=1`, `?used=none`, `?bud=none`, `?as=member`; `?dialog=new-budget` with `&nbm=cost&price=none` or `&nbs=organization` |
| 74 | **Pair a computer** | A page in the shell | The three steps of pairing by code, opened by the link the CLI prints (6.5) | no code; the code looked up; paired; a code nobody waits with | WRK-3 | `/workers/pair` with `?code=K7Q4-MXAB`, `&pw=paired`, `?pw=none` |
| 75 | **The desktop app before the shell** | Two single cards | The instance's address; email and password (section 12) | an address that is not one; a refused sign-in | DSK-1 | `/desktop/instance` with `?st=bad`; `/desktop/sign-in` with `?st=wrong` |
| 76 | **This computer** | A page of four cards, in the desktop app | The embedded worker's state and identity; the pairing that waits; the account; the instance (section 12) | each of the six states; the four sentences of Not paired and Offline; signed out; a pairing that cannot start; loading; opened in a browser | DSK-2, WRK-20 | `/this-computer` with `?ph=not_paired`, `revoked`, `pairing`, `connecting`, `offline`, `stopped`, `unknown`, `replaced`, `elsewhere` or `loading`; `&so=1`; `&pe=start`; `?web=1` |
| 77 | **A move outside its dialog** | A banner on the team's page and on the issue; a row in the team's Settings; the issue's status line and system line; the issue's own worker | Section 6.4 | waiting, fetching, cutting over; one issue left behind; moved from what was saved; failed; the last move; someone who may not move; the issue while it moves; moved in the same session, in a new one, and from an offline source; an issue with its own worker | WRK-12, AGT-8, D32 | `/team/web?mv=wait`, `fetch`, `cut`, `part`, `off` or `failed`; `/team/web/settings?last=1`; `/issue/GRM-142?run=moving`; `/issue/GRM-142?run=reseeded`, and with `&seed=same` or `offline`; `/issue/GRM-142?own=1` |
| 78 | **Connect an app** | A single card outside the shell; two pages for an app that cannot be trusted | The host the answer goes to, as the largest line; the name the app gave itself, quoted, with where it is published or that it is not verified; the organization; the scopes; what it means; Deny and Allow (6.14) | an app published at an address, one that registered itself, one whose name looks like Gremlet's own, one on this computer, one that returns to another host than it is published at; several organizations; a role that lacks some scopes, or all; only read and issues ticked; a scope the role holds and an elevated one, not ticked and ticked; nothing ticked; checking; a request that is gone; an unknown app; a return address that was not registered; a failure; allowed; denied | MCP-3 | `/oauth/consent` with `?kind=unverified` (and `&name=own`) or `local`, `&back=other`, `&orgs=2` (and `&ocorg=1`), `&as=member&req=wide`, `&req=wide&st=elev`, `&st=none`, `empty`, `loading`, `gone`, `fail`, `allowed` or `denied`; `/oauth/consent?error=unknown_client` or `redirect_mismatch` |
| 79 | **Sign in the CLI** | A single card outside the shell, in three steps | The code; then where the sign-in came from and when, the code again, the app, the organization, and the scopes the CLI asked for with only read and issues ticked; then the answer (6.14) | no code; a wrong code; too many; several organizations, another one chosen, the code being read there, a read that fails; an elevated scope ticked; nothing ticked; a CLI that asked for less; a member; a role that allows nothing; a failure; approved, denied, a code that no longer works | CMD-4 | `/device` with `?st=wrong` or `many`; `/device?code=K7Q4-MXAB` with `&orgs=2`, `&orgs=2&org=1`, `&orgs=2&org=1&st=reading`, `&orgs=2&st=readfail`, `&st=elev`, `empty` or `fail`, `&req=two`, `&as=member`, `&as=member&req=admin`; `/device?st=approved`, `denied` or `gone` |
| 80 | **Tokens** | Two blocks in Settings; five dialogs | Personal access tokens and connected apps, each with Revoke; New token; the token shown once; Revoke tokens and connected apps on Members (6.14, 6.13) | each list empty, loading and failing by itself; an expired and a revoked token; an app that is not verified; two sign-ins of one client, a client under the CLI's name, a long name, a client the instance no longer keeps and a sign-in not used yet; more sign-ins than a page; several organizations; a member; each refusal of New token; copied, and a copy that fails; revoke, a revoke that fails and a sign-in that had already ended | MCP-3, CMD-4, IAM-7 | `/settings/tokens` with `?tok=none`, `loading` or `error`, and `?apps=none`, `loading`, `error`, `hard` or `more`, with `&orgs=2`; `?dialog=token-new` with `&tok=name`, `where`, `scope` or `fail`; `?dialog=token-made` with `&tok=copied` or `copy-fail`; `?dialog=token-revoke&arg=build server`; `?dialog=app-revoke&arg=1`, the sign-in by its place in the list, with `&tok=fail` or `ended`; `/settings/members?dialog=end-access&arg=wen` |
| 81 | **Set a new password** | One card outside the shell | A new password, by a link an owner or admin made (6.13) | checking the link; a password too short; a link that does not work; too many attempts; could not set it; changed | IAM-1 | `/password-reset` with `?st=checking`, `short`, `gone`, `many`, `fail` or `done` |

Specified here but not drawn in the prototype: the effective-permissions view (GOV-13, P1; 6.8), and the one rule for what is a member's (NTF-4, P1; 6.3), which changes what the inbox lists and no layout. Of the first release's screens (rows 44 to 50), the lists cut at 200 commits and 1,000 files and a checkout with no branch are specified in 6.1 and not drawn.

## 6. Flows

### 6.1 The issue as a conversation

The issue view is the product. It has four parts.

**Header.** Key, title (click to rename), status, the team chip (click to reassign or hand over), a menu (copy link, pause issue, move issue, change project, cancel) and the pane toggle.

**Conversation.** One column, newest at the bottom, with seven kinds of entry:

| Entry | Looks like |
| - | - |
| A person's message | Round avatar, name, time, the text in a soft bubble, and its receipt (4.4). It appears when the team has read it; until then it is in the pending strip. |
| A team's message | The lead's square avatar, its name and role, time, plain text without a bubble. Streams while it is written. |
| Work | One collapsed line per stretch of work: "Worked for 4m 31s · 16 steps" with the avatars of the subagents involved. Open, it lists steps: a thought with its duration, a tool call with its target and time, and one **subagent card** per subagent with its brief, its own steps and a link to its full session. A running step shows a spinner and a running clock. |
| An ask | The card of 4.3, in place. Answered asks collapse to one line: "You approved the merge · 14:09". |
| A deliverable | A card at the end of the run that submitted it: what the team hands over for a person to judge, with its review (below, **Deliverables and their review**). |
| A compaction | Where the harness compacts a session (AGT-22, D69), the full session of that agent shows it as an event of its own, at the step where it happened: "The conversation was compacted automatically" or "The conversation was compacted on request" when a person or the agent asked for it, with "Mon 17:23 · step 24 of run 1" beside it. Then the sizes the harness reports, before and after: "182,000 → 41,000 tokens", or "was 182,000 tokens" when it reports only one: a figure the harness does not give has no row, and with neither the event says "oh-my-pi does not say how large the context was." The harness's summary is behind "Show it" where there is one. Last, what became of the standing context, which Gremlet checks by the hash of its bundle: "still in force. Nothing was sent again."; or "no longer in force after the compaction. Delivered again at 17:23, with a pointer to the plan of this issue and to Core team's memory.", with "It reached Rivet with its next request." where the harness takes it only with a request; or "Not checked yet." until the check has run. A compaction that failed is one line at its step, "A compaction failed at step 24 of run 1. The session went on with its context as it was. It is not counted." With every agent shown, it is one step inside the run's work ("compaction · 182k → 41k tokens · standing context delivered again"). Where a harness reports no compaction, that agent's session says what Gremlet cannot see: "oh-my-pi does not report when it compacts a session, so none is shown here. Gremlet cannot tell whether one happened in this run, or check the standing context after it." |
| A system line | A divider or a single sentence: "Run 3 · started by your comment · 14:02", "mira-mbp went offline at 14:03. Nothing is lost…", "This issue moved from mira-mbp to atlas at 13:58. Rivet starts a new session there. It starts from the issue, its comments, its deliverables and Rivet's last messages, not from the whole earlier conversation." |

Runs are divided by a thin header naming the trigger: assignment, your comment, CI result, a timer, an answer. That header carries the outcome once the run ends (finished, waiting on…, needs you, failed, stopped by…), the run's time and tokens, and its compactions when it had any ("6m 02s · 88k tokens · 1 compaction"). Where the lead left one, the run's one-line note is a muted line of its own under that header, and the team's Finished runs shows the same note (6.2).

The size at which a session is compacted is a setting of the team. On its Settings tab, under the harness, **Compact the context at** takes a number of tokens from 10,000 to 10,000,000; empty leaves the size to the harness, and the row then reads "The harness's own". A number outside the range is refused in the field: "Between 10,000 and 10,000,000 tokens, or empty for the harness's own." Under it: "When a session's context reaches this size, oh-my-pi compacts it, and Gremlet checks the standing context and delivers it again if it is gone. Empty leaves the size to the harness. A change applies from the next run." Where the harness has no threshold to set, the row is text: "Not available", and "oh-my-pi has no threshold to set, so it compacts when it decides to." A member who is not an owner or admin reads the value as text.

**An edit, as a diff** (US-15, RUN-12). In an open work block, a step that changes a file shows what it changed, under the step. It is the same for the lead's steps and a subagent's, and in an agent's full session. The step's line names the file and counts the lines ("edit crates/gremlet-server/src/pairing.rs +27 −2"); where the path is too long its directory is cut, never the file's name. Under it is the diff: removed lines with a "−" on the theme's diff-del colour, added lines with a "+" on diff-add, long lines wrapped, so nothing scrolls sideways at any width. A diff longer than 24 lines shows its first 24 and "Show all 29 lines". A collapsed work block shows no diff.

The browser reads the diff from what the tool call was given, so it is there the moment the step is written and needs nothing from the worker's disk. What each kind of step shows:

| Step | Shows |
| - | - |
| An edit | The lines removed and the lines added, without line numbers: the call does not say where in the file they are. |
| A new file | "new file" on the step's line, and every line added. |
| A deleted file | Every line removed, where the call carries them; otherwise the step's line alone. |
| A renamed file | "Renamed from crates/gremlet-server/src/workers.rs.", and the edit if the step also changed lines. |
| An edit by oh-my-pi | The new lines under "Replaces lines 31-33", and one sentence: "An edit by oh-my-pi shows its new lines, not the lines they replaced." The removed lines appear once its adapter forwards the diff the tool returns. |
| A call that failed or was denied | The diff dimmed, under "Not applied: the call was denied." |
| A command that changed files | No diff: a command is not an edit. What it changed is in Changes when the run ends. |

A refused write is the card of 6.4 (Repository access), not a diff. Under the work of a run that has ended, one link, "Changes when this run ended", opens the Changes view (below) at that run's report. A run that is going has none.

While a run is live the view sticks to the bottom; scrolling up releases it and shows a "Jump to live" pill. Reasoning is shown as a summary line ("thought for 8s"); the text of the reasoning summary opens on click and is off by default in the Session pane's filter.

**Status line and composer.** Section 4.2 and 4.4. The composer's lower row holds, left to right: attach; **to whom** (the team, or "note for people"); **the harness, model and effort** in force for the lead (the model and effort can be overridden for this issue, AGT-6; the harness cannot, and the chip says so); **the worker** with its online dot (click to move the issue); and the send button. These chips are the answer to "who exactly will read this, with what, where" and they are always visible, never behind a settings page. On a phone only the first chip stays; the others move into the pane sheet.

**Context pane.** Five tabs.

| Tab | Holds |
| - | - |
| Overview | Properties (status, team, priority, project, labels, parent, responsible member). **Deliverables**: every deliverable of the issue, newest first, with its kind, title, reference and review state. A document's row opens the document view (below). A pull request's row has the link out and its checks one per line with duration and the commit they passed at; the checks are drawn ahead of the platform (17.5). **Runs**: every run with trigger, outcome, time and tokens, and its compactions when it had any. **This run**: worker, account ("mira-mbp · Claude Max", with "At own risk" where D28 applies), the account's limit as last seen, usage so far. It follows the run: after a move it names the new worker and what pays there, the organization's key included, and "None" with the cause while nothing can pay. |
| Session | The agents on this issue as a tree (lead, then subagents) with runs, steps and tokens each; choosing one filters the conversation to that agent's full session (RUN-10). Filters: steps and tool calls, reasoning summaries, full tool output. Usage on this issue with cost marked *Estimate* on a subscription, and the number of compactions, which opens the event in the lead's session ("Not reported by oh-my-pi" where the harness reports none). Where the session is stored and whether it can resume elsewhere. Copy link to this moment. |
| Changes | The short form of the Changes view (below): each repository's branch and whether it is pushed, which report this is, the files not committed and the files committed with their counts, and **Open changes**. Choosing a file opens the view at that file. Each pull request of the issue is a line under its repository's branch, as in the view's strip. Inline comments on lines are P1 (RUN-13) and arrive as comments on the issue. |
| Terminal | A live terminal into this issue's workspace (WRK-17, D71), for whoever may open one: the worker's owner on a personal worker; the issue's responsible member and the organization's owners and admins on a shared one. Others do not see the tab. Above it: "A shell in this issue's workspace on atlas. The team keeps working and does not see what you do here. Nothing typed here is recorded." An idle terminal ends by itself and says so, with Open again. |
| Context | What this run was told: the agents, the rules compiled for each with their load mode and owner, the bundle's time. If a rule changed after the run started, a notice says the run keeps the context it started with and the new text applies from the next run. Links to the team's effective context. |

**The Changes view** (US-15, US-16, RUN-12). One place answers "what has this issue changed so far". It is a view of the issue beside the conversation, at `/issue/GRM-142/changes`. On a wide window the issue's header holds a chip, "Changes 9", and the view has a switch, **Conversation · Changes**. On a phone it opens from the Changes tab of the pane sheet ("Open changes") and from the link under a run.

The view shows a **report**: what the worker found in the issue's workspace when a run ended. The platform keeps it, and nothing reads a worker's disk while someone looks, so the view is the same when the worker is offline, the checkout is parked or the workspace has been released. It always says which report it is.

- **The strip.** One line per repository of the workspace: its name, the branch, and one of three marks: **Pushed**, **Not all commits pushed**, **Not pushed**. There is no mark while nothing is committed. A checkout with no branch reads "detached at 9c41e7a". Under them, which report this is: "As of the report at 14:06 from mira-mbp, when run 3 ended." While a run is going the line adds "Run 3 is going; its changes appear when it ends." An issue with more than one report has a button, "Run 3", that lists them ("When run 2 ended · Mon 17:44"); on an earlier one the line adds "A later run has reported since. See the latest". An issue keeps its newest 20 reports. After the issue closes the line adds "The workspace was released when the issue closed; this report is kept."
- **The pull request.** Under a repository's line, one line per pull request among the issue's deliverables, newest first: its number as a link out, **Open**, **Merged** ("The change is in the base branch.") or **Closed** ("Closed without merging."), and the commit it is at. Where that commit is not the report's, the line says which one is ahead: "This report is at 4d2e1f0: the newer commits are not pushed." or "The pull request has newer commits than this report, which is at a81f3c2." An open pull request's line ends with the review state of its deliverable ("Waiting for review"), which opens its card in the conversation. An issue with no pull request has no such line. The line needs no read of its own: it is drawn from the issue's deliverables.
- **Two scopes**, a switch with counts. **Not committed** is the edits in the workspace that no commit held when the run ended, new files among them. **Committed** is what the commits on the branch changed, against the branch it started from. The view opens on Not committed when it has files, otherwise on Committed. There is no third scope: the committed list is the whole change against the base.
- **Left**, under the switch. For Committed, the **commits**, newest first, each with its short hash, subject, author as the commit names them, time and the run that made it. Then the **files**: the path (its directory cut in the middle, the file's name kept), "new", "deleted" or "renamed", and the added and removed lines, or "binary". With several repositories each has its heading, its commits and its files.
- **Right**, the diffs, one block per file in the order of the list. A block's header has the path, the kind (Changed, New file, Deleted, Renamed with "Was crates/gremlet-server/src/workers.rs" under it, Copied, Type changed), the counts and a fold. The diff is unified: the old and the new line number on every line, each hunk under its heading, long lines wrapped. The browser draws it from the text of `git diff` for that one file.
- **A file with no diff to show** says why, in its block, and stays in the list with its counts: "A binary file. It has no lines to show."; "This file's diff is too large to show: 1.2 MB, and the limit is 256 KB."; "This file's diff was not kept. The report had reached its limit: 4 MB of diffs, or 300 files with a diff in one list."
- **A document** (Markdown or plain text) has a chip, "Document", in the header of its block. Where the file is also a deliverable of the issue, the header has **Read rendered**, which opens the document view (below). On a phone both are on the file's own screen.

**On a phone** the view is two screens. The first holds the strip, the switch, the commits and the files, each row 40 px high. A file opens its diff as a pushed screen: back, the file's name and counts as the title, the diff with the new line number only (the old one on a removed line), and **Previous file** and **Next file** under it. Lines wrap, so the page never scrolls sideways.

States of the view (in the prototype under `?chg=`, with `?run=` for a run that is going or has ended):

| State | The view says |
| - | - |
| No run has finished | "No run has finished yet. A team's changes are reported when a run ends. Until then, each edit is in the conversation as it is made." There is no strip. |
| A report with no change | The strip, and "Nothing has changed. When run 2 ended, the workspace was as the repository was when the work started." |
| Nothing committed | Not committed lists the files. Committed says "Nothing is committed yet. The work so far is under Not committed." |
| Everything committed | Not committed says "Nothing was left out of a commit when the run ended." |
| A team that only reads | "No changes are reported for this issue. Management reads gremlet/gremlet and cannot change it, so its runs report no changes." Where a writing team also worked on the issue, its reports are shown as usual. |
| A project without a repository | "No repository in this project. Launch has no repository, so its runs report no changes." A writing team's document is the deliverable card in the conversation (US-16), not this view. |
| More than 200 commits, or more than 1,000 files in a list | The list ends with "The first 200 commits are listed." or "The first 1,000 files are listed." |
| Loading; failed | A skeleton of the strip and both columns; "Changes could not be loaded. The conversation is not affected." with **Try again**. |

Not in the first release, each with its place in section 14: a pull request's draft state, its checks and whether it can merge; a rendered view of a changed document that is not a deliverable; pictures side by side; folding generated files; a side-by-side diff; opening the unchanged lines between hunks; comments on a line (RUN-13).

**Deliverables and their review** (US-16). A deliverable is what a team hands over for a person to judge: a pull request, a branch, a document in the repository, or a link. Each one is a card in the conversation at the end of the run that submitted it, a row under Deliverables in the Overview pane and, for the member responsible for the issue, a card in the inbox (6.3). One card serves the four kinds. Its head has the icon of the kind, the title and the review state. Under it: one line of reference, the note the team wrote, who submitted it ("Rivet of Core team submitted it at the end of run 2 · Mon 17:43", or "Mira Kovač added it at 14:05. Nothing waits on it." for one a person added), and then the review or the buttons.

| Kind | Reference | Opens |
| - | - | - |
| Pull request | "gremlet#31 · Open · at 9c41e7a", the number a link out | **Changes**, at Committed |
| Branch | "Branch grm-142-pairing-code in gremlet/gremlet · at 9c41e7a" | **Changes** |
| Document | "docs/architecture.md in gremlet/gremlet · at 9c41e7a" | **Read**, the document view |
| Link | The address, as host and path | **Open the link**, in a new tab |

A branch or a document is not always there to read, and the card says why in one line:

| What the platform has | The card says |
| - | - |
| Nothing yet, because the run is going | "The text arrives when this run ends." or, for a branch, "The commit is recorded when this run ends." The review buttons are off, over "You can review it when the run ends and the text is here." |
| A branch that was not pushed | "Not pushed. The branch was not on the remote when the run ended, so there is nothing to fetch." |
| A document larger than 256 KB | "Larger than 256 KB, so it is not shown here. Its diff is in Changes." **Changes** takes the place of Read. |
| A file that is not text | "Not a text file, so it is not shown here." |

People review, and anyone who may read the issue can. A team does not review a deliverable; a managing team says what it thinks in a comment. A card that waits has two buttons:

- **Approve** opens a field, "Add a comment (optional)", over "Approving merges nothing. A comment is posted on this issue.", and **Approve** sends. There is no second press, because approving changes nothing outside the issue.
- **Request changes** opens a field, "What should change?", over "Core team is woken with what you write. It is posted as your comment on this issue." The comment is required: **Send** is off while the field is empty.
- While it is sent the button reads "Sending…". If someone else reviewed the deliverable in the meantime, or the team withdrew it, nothing is sent and the card says so over the state it is in now: "Tomás Herrera approved this a moment ago. Your review was not sent."

| Review state | The card says |
| - | - |
| Waiting for review | The two buttons. On a deliverable a person added, **Withdraw** beside them. |
| Approved | "Mira Kovač approved it at 14:20." with her comment. On a pull request it adds "Approving merged nothing. Merging is Core team's step, and it asks first." |
| Changes requested | "Mira Kovač asked for changes at 14:20:" with the comment quoted, then "Core team was woken with this comment." |
| Withdrawn | "Core team withdrew it at 14:31. Nothing waits on it." There are no buttons. |

A newer deliverable of the same file, branch or pull request does not replace an older one: each keeps its own card and row. In the prototype the states are under `?dlv=`, `?rev=`, `?dc=` and `?kind=`, and `?dv=pr` applies them to the pull request's card.

**A document, rendered, with what changed** (US-16). **Read** on a document's card, its row in the Overview pane and **Read rendered** in Changes open the document view, at `/issue/GRM-142/doc`. On a wide window it takes the conversation's place, with **Conversation** in its header; on a phone it is a pushed screen. The title is the file's path. Under it are the deliverable's title and review state, where it is and who submitted it ("In gremlet/gremlet, at 9c41e7a. Rivet of Core team submitted it at the end of run 2."), a switch of three, and **Request changes** and **Approve**: the same review as on the card, here because this is where the person reads. On a phone the two buttons are a bar at the bottom.

- **Document** is the text as submitted, rendered. The browser renders Markdown and never inserts HTML from the text: markup it does not render is shown as text, and the header then says "Some markup in this file is shown as text." A picture is a frame with its name, "Image: pairing-flow.png, not shown", because the platform sends text and no pictures.
- **What changed** is the same rendering with the difference from the text it replaced marked at two levels. A block that is new has a bar at its side in the added colour. A block that is gone stays where it was, struck through, with a bar in the removed colour. Inside a block that changed, the words that went are struck through and the words that came are underlined. A line above says how much, and how to read it: "2 paragraphs changed, 2 added and 1 removed since the text it replaces. Added text is underlined and has a bar at its side; removed text is struck through." Colour is never the only mark.
- **Source** is the file's diff, as the Changes view draws it.

| State (`?docs=`) | The view says |
| - | - |
| A new document | "New document. There is no earlier text to compare." over the text. What changed is off. |
| Nothing changed | What changed says "The text is the same as before." |
| The text is not here yet | "The text is not here yet. It arrives when run 3 ends. Until then each edit is in the conversation as it is made." What changed, Source and the review are off. |
| Too large; not text | "Too large to show here. docs/architecture.md is larger than 256 KB. Its diff is in Changes." with **Open changes**; "Not a text file. It has no text to render." |
| Plain text (.txt, .rst, .adoc) | The text as written, line by line. What changed marks whole lines: "2 lines added and 2 removed since the text it replaces." |
| A later run changed the file | "This is the text as submitted. A later run changed the file: see Changes." |
| Reviewed | The review as on the card, above the text, and no buttons. |
| Loading; failed | A skeleton; "The document could not be loaded. The conversation is not affected." with **Try again**. |

**States of the issue view** (all in the prototype under `?run=`):

| State | Conversation | Status line and composer |
| - | - | - |
| Live run | Streaming message, open work block | Working + Stop; button says Steer |
| Needs you | The ask card is the last entry | Needs you + Show; button says Send |
| Stopped | "You stopped this run at 14:06. The session and the workspace are saved. Nothing runs on this issue until you resume it." | Stopped by you + Resume |
| Worker offline | "mira-mbp went offline at 14:03. Nothing is lost: the worker keeps its events and sends them when it reconnects. On a personal worker a run waits as long as it takes." | Worker offline + Move issue |
| Waiting on a limit | "Run 3 ended at 14:06 because atlas's Claude Max limit was reached. It resumes by itself at 16:40…" | Waiting on a limit |
| Paused by budget | "Run 3 was stopped at 14:06: Core team reached its weekly run-time budget (20 h)…" | Paused by budget + Raise the limit |
| Session re-seeded | The sentence above about the new session | as live |
| Failed | The error in words, what was tried ("2 of 2 attempts"), the last 20 lines of harness output on demand | Failed + Retry |
| Waiting for the checkout | "atlas keeps one checkout of gremlet/gremlet that one writing team uses at a time. Core team 2 holds it for GRM-144 and lets go when its run and its background commands end. Core team is next; nothing is lost while it waits." | Waiting for the checkout + See the queue |
| Held: no disk space | "atlas has no room for its workspace: Gremlet uses 119.2 of its 120 GB there, and nothing that is safe to remove is left. The run starts by itself when space is freed." | Held: no disk space + Free space |
| Holding triggers | "GRM-142 started 12 runs in the last hour, the most one issue may start. The 3 CI results that arrived since are kept and delivered together at 14:31, in one run. Your own message is never held: send one and a run starts now." | Holding triggers; Send starts a run now |
| Held: no progress | "Since then 5 more runs started on this issue and none of them changed anything, so the issue is held." Then the card of 6.11 | Held: no progress; the card has the buttons |
| Responsible member deactivated, run going | "Tomás Herrera is responsible for this issue and was deactivated at 14:06. Run 3 finishes. After it nothing runs on the issue until it has another responsible member." | as live |
| Held: no responsible member | "Tomás Herrera is responsible for this issue and was deactivated at 14:06. Nothing runs on it until it has another responsible member. Choose one under Responsible in the issue's Overview." | Held: no responsible member |
| Needs recovery | "Run 3 began to end at 14:07 and should have taken seconds. mira-mbp has not answered since, so Gremlet cannot confirm that the run is over. Core team is held by it." Then the card of 6.11 | Needs recovery + End the run now |
| Ended without its worker | "You ended run 3 at 14:21 without waiting for mira-mbp. The run is marked lost and fenced: nothing it sends from now on is accepted. Work up to the checkpoint of 14:03 is kept. Its usage is unknown until mira-mbp reports it, and nothing waits for that." | Ended by you; Send starts run 4 from the checkpoint |

The first two of the added states belong to the workspace policy (6.10) and the last four to the guards (6.11). An issue that has not started and cannot start has no run to describe; it carries the statement of 6.11 instead.

### 6.2 Giving work to a team

There are three ways, and they converge on the same thing: an issue assigned to a team (ISS-4, ISS-10, TEAM-15).

1. **From anywhere:** `C`, the pencil in the sidebar, the palette, or the desktop global shortcut opens **New issue**. One text box ("What needs doing? One sentence is enough."). In the header: the project, preset to the one the person is in. Under the box: that project's teams as chips, each with its lead's avatar, and priority. Changing the project changes the teams offered, because an issue can only be given to a team of its project. The title is written from the first line and can be changed later; the footer says the key the issue will get ("Becomes GRM-146"). Before sending, one line says where the issue lands: "Core team is working on GRM-142. This will be 3rd in its queue, after GRM-143. **Management is free.**" When the chosen team cannot start the issue, that line is the statement of 6.11 instead, with its one action ("Core team cannot start this. Core team used its 20 hours of run time for this week. · Raise the limit"), so a person learns it before sending and not an hour later. The button names the team: "Give to Core team". `⌘⏎` sends.
2. **From a team's chat:** if the team is free, the composer says "Give Management something to do", the button says **New issue**, and the hint says "Opens a new issue for Management. The title is written from your first line." If the team is working, the composer steers its current issue, and says so ("Steer Core team on GRM-142"); the queue beside it has "New issue" for work that should wait its turn.
3. **By delegation:** a team or a person breaks an issue into sub-issues for other teams (ISS-6). In the conversation this is a tool step ("`issue_create` GRM-143 · Show the key fingerprint…") and the parent's Overview lists children with their status sentences. A managing team does this with every issue it takes: it gives the work to a free team under it, or, when its staffing allows, hires another team to work in parallel (6.4).

The **team's Chat tab** is where a person "talks to a team". Its left column lists the team's issues in the order that matters: *Now* (the one active issue), *Needs you*, *Up next* (the queue, numbered), *Waiting*, *Done*. Its right side is the selected issue's conversation with the same composer as the issue view and an "Open issue" link. So TEAM-17's "current issue first, queue and past issues one step away" is literal.

**The team's Queue tab** holds *Now*, *Up next* (ordered by priority, then by how long the oldest trigger has waited) and *Not holding the team*, and under them **Finished runs**, newest first: one row per ended run of the team with its outcome (Finished, Waiting, Needs you, Failed, Stopped), the issue as a link and its title, the run's one-line note on a line of its own, and muted "ended 13:43 · 2m 10s" with "· 1 compaction" when the run had any. A failed or stopped run with no note shows what the platform gives instead, and a run with neither has no second line: nothing is invented. Waiting names what it waits for when the issue's wait is known. **Show earlier** reads more; there is no page cursor. The finished runs come from the runs of the team, newest first (17.19, row 216). A last section, **Issues by status**, groups the team's most recent visible issues by their status, each with its keys and its count.

### 6.3 Inbox

Three tabs, in the order of urgency:

| Tab | Contains | An item is |
| - | - | - |
| **Needs you** | Every card that asks me to act and is not settled, read or not, newest first. The count on the sidebar, the bottom bar and the app icon is this number. | An ask card with its buttons (4.3), or one of the cards the platform raises (below). |
| **Waiting on others** | Things I am responsible for that are stuck on another person or on a failure: an ask only Tomás can answer, a run that failed after its retries. Drawn ahead of the platform (17.6). | A card with the reason and who it waits on; an ask is its ask card, disabled (4.3). A person who may update the issue gets **Take over this issue**. |
| **Updates** | What tells me something and asks nothing: a mention, a review someone gave on my issue, a budget at a threshold. Also the cards that needed me and are settled. | One row each (below). Unread ones are semibold with a dot; opening or `E` marks read. |

Acting from the inbox:

- A reversible answer applies at once, the card leaves the list, and a toast offers Undo for 5 seconds. The next card takes focus.
- An irreversible approval needs the second press on the same card (4.5).
- **Read**, **Open the issue** or clicking the title opens the issue. On screens wider than 1100 px the issue opens beside the list, at the ask, so a person can read the last message and the ask together and answer without leaving the inbox.
- Keys: `J`/`K` move, `A` approves, `D` denies, `1` to `9` choose an option, `O` or `⏎` opens, `E` marks the focused row read or unread.

Empty: "Nothing needs you. The gremlins have it. Anything that needs a decision shows up here and on your phone."

Read state and the three lists are kept on the server per member, so the phone, the desktop app and the CLI agree.

**A row.** Every card is a notification the platform keeps for the member, and every row has the same parts on a desktop and a phone: a dot and a semibold title while it is unread; the avatar of the issue's team, or the gauge icon where the card has no issue, as a budget's has none; who asks or, where the platform does not say, a word for the kind; the title; the issue; the start of the question, the error or the comment, on two lines at most; the time; and what the row offers.

| Card | The row says | It offers |
| - | - | - |
| A question, a secret, a step by hand; an approval, a hire request among them | The ask card of 4.3 | Its answers |
| A deliverable to review | "Launch team submitted for review", the title and the team's note | Read · Request changes · Approve (6.1) |
| A run that ended needing me | "Needs you" · "A run needs you: portable-pty needs a newer Rust than the workspace pins" | **Open the issue** |
| A run that failed | "Run failed" · "A run failed: Codex CLI exited with code 1 after 14s", with the start of the error | **Open the issue**, where Retry is |
| A run a worker refused to start | "Could not start" · "A worker refused to start the run: atlas is draining and takes no new runs" | **Open the issue** |
| A budget that is used up | "Budget used up" · "Raise the budget of Web team: its runs limit is used up" · "Used 40 of 40 runs." It has no issue and names Usage and budgets instead | Open usage · **Raise the limit** |
| An issue that is held | The card of 6.11 | Its buttons |
| In Updates: a mention; a review someone gave; a budget at a threshold | "Mention", "Reviewed" or "Budget", the title, and the start of the comment | It opens the issue, or Usage |
| In Updates: a card that is settled | Its word with "settled 11:02", and the title in grey | It opens the issue |

**Read and unread.** Opening an issue marks its cards read, in every client. A row also has a button, shown on hover and on focus on a desktop and always on a phone: **Mark as read**, or **Mark as unread**. Reading a card in Needs you does not remove it; it stays until it is settled. Updates has **Unread only** and, while one of its rows is unread, **Mark all as read**, which marks what was on the screen when it was pressed and says how many ("2 marked as read."). The Updates tab carries a dot while one of its rows is unread. It never carries a number: the number in the inbox is what needs me.

**While I look.** A card that someone else settles folds in place to one line, "Settled at 14:09. It no longer needs you.", loses its buttons, and is in Updates from the next load. A card that arrives is added at the top and announced ("1 new in Needs you"); when the list is scrolled a pill, "1 new", takes the person there, so nothing moves under the pointer. A list longer than a page ends with **Show earlier**.

**Turning push on.** While this browser gets no push, one line stands above the list: "Get what needs you on this device." with **Turn on push** and **Not now**. The browser's own question comes only after that press (section 8). On an iPhone where the app is not installed the line says how: "To get what needs you on this iPhone, add Gremlet to the Home Screen: Share, then Add to Home Screen. Then turn push on there."

States of the inbox, beyond those of 4.6 (in the prototype under `?ntf=`, `?upd=` and `?push=`):

| State | The inbox shows |
| - | - |
| Rows from the notification alone (`ntf=plain`) | What the web client draws until it can tell which ask a card is about (17.6): the word, the title as the platform wrote it, the excerpt and **Open the issue** |
| Settled while I look (`ntf=settled`) | The folded line |
| A new card (`ntf=new`) | The pill |
| More than a page (`ntf=more`, `loadingmore`) | **Show earlier**; skeleton rows while it loads |
| Updates, unread only (`upd=unread`) | The unread rows; with none (`upd=caughtup`): "Nothing unread. Everything here has been seen." with **Show all** |
| Updates, all read (`upd=allread`) | No dot on the tab and no Mark all as read |
| No updates (`upd=empty`) | "Nothing new. Nothing has happened that you have not seen." |
| Push is not on for this browser (`push=offer`, `push=iphone`) | The line above the list |

**Cards the platform raises.** Three cards in Needs you are not questions from a team: *Cannot run*, for a cause under one of my issues; *Held: no progress*; and *Needs recovery* (6.11). They look like asks, their buttons are the actions that clear the cause, and they leave the list when the cause clears, whoever cleared it. One cause is one card for a member, however many of their issues wait on it; the card lists them. A hire request that waits for a person (6.4) is an approval with a body of its own.

**What is mine, written once** (NTF-4, P1; specified here, not drawn). The three tabs are readings of one rule that the server holds. An issue is a member's when they created it, it is assigned to them, they are its responsible member, they commented on it, they were mentioned in it, an open ask or approval on it names them among those who may answer, or they follow it. *Needs you* is what needs the member: the asks and approvals they may answer; failed runs on their issues, each with an excerpt of the error; mentions; budget, stuck-delegation and recovery cards; and their own workers and connections that need reconnecting. One query on the server defines that list, and the number on the sidebar, the tab, the app icon and the phone is its count, so two clients cannot disagree. The rule changes what the lists hold and no layout. The first release already has a failed run on my issue in *Needs you*, as a card with the start of the error. When the rule ships, a worker of mine that needs reconnecting becomes a card there, and *Updates* becomes "what changed on what is mine", which makes following (P1) one more way for an issue to be mine and nothing else.

### 6.4 Projects and teams

**The organization chart.** The Organization page is the primary map: who answers to whom. It shows the same teams in two ways behind one switch, *Chart* and *By project*, and carries two actions, **Hire** and **Add a project**.

The chart starts with people. Each member who is responsible for a top team is a round node ("Mira Kovač · Owner · responsible for 4 teams") with that team under them, and under a team are the teams that report to it. The page's first sentence says what the lines mean: "Who answers to whom. Work comes down the lines as issues, and what blocks a team goes back up. A team works in its parent's project unless it has its own."

A team's node holds, top to bottom:

| Line | Shows |
| - | - |
| Lead avatar, name, status sentence | The same sentence as the sidebar row and the issue's status line. |
| Current issue | Key and title of what the team is on, and how many open issues it has ("2 open issues"); on a managing team also its branch ("2 open issues · 9 in its branch"); "No open issue" when it is free. |
| Hiring | On a managing team, what it may hire and how much of each limit is in use: "1 of 3 on demand · 2 of 5 hires this week · 1 of 3 levels deep", each part in the warning colour at its maximum, "no limit" where nobody set one, and "People hire" with no numbers when only people hire (6.4, Staffing; 17.19). |
| Roster and harness | The agents' avatars and the harness name. |
| Project | A chip with the project's icon and name when the team has a project of its own; the words "in Gremlet" when it works in its parent's. |
| Marks | **Hires** on a managing team that may hire by itself. **On demand** on a team hired that way; its node also has a dashed outline. **Reads only** or **No checkout** on a team that cannot change its project's repository (TEAM-20); a team that writes has no mark, because that is the usual case. |
| Budget | A thin bar and its figure: what the team used of what it holds ("9.2 of 15 h carved" under a managing team), and on a managing team also what it carved to the teams below ("· 49 h carved below") (ORG-14). |

Clicking a node opens the team. Under a managing team a small control says how many teams are below it ("4 teams") and folds the branch. Folded, it carries what would otherwise be hidden: "4 teams · 1 needs you · 8 open issues · 27.6 h used of 49 h carved". A legend under the chart explains the chips.

On a phone the chart is an indented outline of the same nodes with the same fold control. The outline is also the compact layout for a desktop window too narrow for the tree, or an organization too wide for it (about a dozen teams on one level). Nothing is panned or zoomed in M1. The desktop switch to the outline is specified here and not drawn.

The chart is for reading and for starting things. **Hire** opens the hire dialog, where "Reports to" places the new team in the tree. A team's settings name the team it reports to and link back to the chart.

**By project.** The second view lists every project as a section: icon (repository or folder), name, key, repository, open issues and "Hire a team"; under it the project's teams as cards. A team card has the lead avatar, name, purpose, roster avatars, the status sentence, chips for harness, worker and who pays ("Mira pays"), and the budget bar with its figure. Teams are in reporting order, and a team hired on demand has an **On demand** chip. "Add a project" is the page's primary action. A project with no team says so: "No teams yet. Issues in this project wait until a team is hired into it."

**Project page.** Header: name, key, repository, number of teams, open issues, default pool; **Pause project** and **Hire a team**. Five tabs:

| Tab | Holds |
| - | - |
| Teams | First a line that says who staffs the project: "Management staffs this project. It gives each issue to a free team, or hires another from the Development template to work in parallel: 3 of 3 development teams, so the next hire asks you first." It links to that team's staffing; a project nobody staffs says "People staff this project." Then **the project's tree** (below) and **Hire a team**, and under them two lists: **Dismissed**, teams that were hired on demand and let go, each with what it finished and "Hire again"; and **Archived** (below). |
| Issues | The project's issues grouped by status, filtered by its teams. "New issue" opens with the project set. |
| Context | What the project's teams are told, as the project owns it. **Instructions** come first: one text in Markdown, under "Every team in the project reads these, before its own rules." Owners and admins change it in place with **Edit instructions**; an empty one reads "The project has no instructions yet."; everyone else reads "Only owners and admins can change the project's instructions." Then **Project rules**: the rules the project owns, each with who it is for and how it loads, under "Every team in the project inherits these. A team can replace one with a rule of the same key, or switch one off for itself." In a project with a repository the rules are files in it and "Propose a rule" opens a pull request (CTX-10). In a project without one they are edited here. Last, **What each team is told**: for each team, how many of the rules reach it, with a link to that team's Context (6.6). The tab holds no memory, because memory is a team's, and the block ends by saying so: "Memory belongs to a team: open a team to read what it remembers." |
| Workspace | In a project with a repository: how the repository reaches a worker, how much of it is fetched, how much disk it may use, where a worker or a team differs, and what is on each worker now (6.10). |
| Settings | Name and issue key prefix ("keys already written in commits and comments keep working"); where the work lives (repositories, with a link to the Workspace tab; setup, what starts with each workspace; or the project Drive); who staffs it, with a link to that team's staffing; **intake** (ISS-17, D68): the intake team, a picker of the project's teams that suggests the managing team ("Issues that are ready and have no assignee go here, unless a rule below sends them to a team. Its lead passes each one on."), and the routing rules as an ordered list that people who may edit the project reorder by dragging, each row one sentence ("Label *bug*, or a label for *qa* → QA team") with its edit and remove; with neither set the section says "Issues nobody assigns wait unassigned"; hiring into the project (a switch that refuses hires by managing teams, and the limits that are narrower here than in the organization; below); default pool; budget ("shared by its 3 teams; a team's own budget fits inside it"); approvals ("a project can only be stricter than the organization, and a team only stricter than its project"); visibility ("a team is never visible more widely than its project"); secrets by name; archive. |

**The project's tree** (TEAM-13). The Teams tab draws the project's teams as an indented outline, the same on every width, because one project's tree is deep and narrow. At the top is the person the top team reports to ("Mira Kovač · Management reports to you"). Under them is each team in reporting order, one row each: the lead's gremlin, the team's name, which opens the team, its harness, the marks the chart uses (Hires, On demand, Reads only, No checkout), its status sentence and its current issue with a count of the others ("GRM-142 Worker pairing by short-lived code +2"), or "No open issue". On a wide window the row ends with the roster as avatars. A team above this project's teams that lives in another project is shown once, dimmed, with its project ("Management · in Gremlet"), so the line upward is never cut. A branch folds into a count: "2 teams · 1 needs you · 5 open issues".

A row opens to show **who is in the team**: the lead and each subagent on a line, with gremlin, name, role, model and effort ("Rivet · Team lead · Opus 5.5 · high"), the mark of an agent with narrower repository access, and "Open the roster". A team of one agent says "Only its lead. Add subagents in the roster."

The tree is read-only for a member, who sees "Owners and admins hire teams, change who a team reports to, and archive teams." For an owner or admin each row has a menu with the three things a person does to a team's place: **Hire a team under it** (the hire dialog with Reports to already set), **Change who it reports to** and **Archive team…**. The last two are also in the team's Settings ("Reports to Management · Change", and a block **Archive** at the end), so nothing depends on the tree. The organization chart keeps Hire and nothing else: acting from the chart is P1 in TEAM-13.

A project with no team says "No teams yet. Issues in this project wait until a team is hired into it.", and to a member "Ask an owner or admin to hire one."

**Changing who a team reports to** (TEAM-13). It is called that and not "Move", which already means moving a team to another worker (below). The dialog, "Who Core team reports to", says first what the line is for: "Work comes down to Core team from there as issues, and what blocks it goes back up there." Then the choices as radio rows, the present one marked "Now": **Nobody above it** ("It reports to Mira Kovač"), then every other team of the organization grouped by project, each with how many teams report to it. A team under the team itself cannot be chosen and says why: "Under Management: that would make a loop". Under the list, two facts: **Changes**, "Only the reporting line: Management stops giving it work, and Web team may give it work, pause it and read its issues."; **Stays**, "Its project, Gremlet; its issues; its worker; its rules; its budget and who pays." A team with teams under it adds "The 4 teams under Management move with it. A team cannot report to a team under itself, and a line can be at most 16 teams deep." The button names the choice ("Report to Web team") and is disabled until the line differs. A team hired on demand cannot be put elsewhere until someone keeps it: "Core team 2 was hired on demand. It counts against Management's range and holds a budget carved from it, so it stays under Management. Keep this team first; a standing team can report elsewhere.", with **Keep this team**. A refusal by the platform is shown as it comes, with the dialog kept.

**Archiving a team.** An alert dialog, "Archive Web team?", opened from the team's Settings and from the tree's menu. It lists what happens: "Web team leaves the sidebar, the tree and every picker, and takes no new work."; its open issues, by key, "stay in Gremlet with no team" and "wait until someone gives them to another team"; "Its issues, conversations and sessions are kept and can be read."; and "**This is not undone.** To have such a team again, hire one from the Development template." The first press, "Archive Web team", arms the second, "Archive for good". Two things are refused before any press, with the button disabled. Teams report to it: "Management cannot be archived yet. 4 teams report to it: Core team, Web team, Core team 2, Launch team. Change who they report to, or archive them first.", each a link. A run is live on one of its issues: "Rivet is working on GRM-142. A team is archived only when nothing runs on it. Stop the run, or wait until it ends; the session and the workspace are saved either way.", with **Stop the run**. **Archived**, the list under the tree, names each archived team with its lead asleep, when and who archived it and what it finished: "Archived on Monday by Mira Kovač. It finished GRM-101 and GRM-109; its issues, conversations and sessions are kept and can be read. An archived team takes no work and is not brought back."

**Adding a project.** Three steps in one dialog, because a project does nothing until someone works on it.

1. *Project*: where the work lives. Two fields: the GitHub repository (an installation and one of its repositories, or "No GitHub repository") and, when it is not a GitHub one, the other remote's address; leaving both empty is a project with no repository, whose files live in its Drive. Then the name and the issue key prefix, whose help is the rule for its characters ("Start with a letter, up to 10 letters and digits. Leave blank to generate one.").
2. *Staffing*: "Who works on it". The choices are the organization's templates, a tree first: **Product organization** ("A management team with development and writing teams under it"), **One development team**, **One writing team**, and **No teams yet** ("Hire them yourself, one at a time"). Beside the list, **This hires** shows exactly what the choice creates: the managing team, and under it each kind of team with its range ("1 at the start · up to 3"). For a tree, a three-way switch sets how more teams are hired ("Only I hire", "It proposes", "It hires inside the ranges"), and a sentence says what the choice means: "2 teams now. Management hires the rest when the work needs them, up to the top of each range, without asking. Beyond that it asks you." **Reports to** places the new teams in the tree: under nobody ("it reports to you") or under an existing managing team.
3. *Setup*: what every team hired now or later will use. The pool they run on, the responsible member ("Usage is counted against this person unless an issue has another responsible member. The teams Management hires later get the same responsible member."), the harness for each kind of team, the project's budget ("Every team's budget, including teams hired on demand, comes from inside it."), and the intake team, preset to the managing team when the staffing has one ("Issues nobody assigns go to Management first") (D68).

The button says what happens: "Create Website with 2 teams". A project can be created with no team; its page then offers the hire.

**Team header** (on every tab): avatar, the project as a link before the name ("Gremlet / Core team"), status sentence, harness, worker, responsible member; **Pause** and **Move**. Under the header, one block: **Worker** with its name, the team's usage as a chip ("16.1 of 20 h this week", "Budget used up" at its limit, "Nothing used this week" at the start of a period, "6.4 h this week" when the team has no budget of its own), and the credential under **Last placed run** ("Claude Max · Anthropic", "Organization key", or "No run has used a credential yet") whose title says "The credential its last placed run used. The next run's limit is not readable here." The block is the honest answer to a read the platform does not have, and the usage chip opens Budget.

**Roster editor.** Left, the agents: the lead first, then subagents, each with avatar, name, role and model. Right, the selected agent:

| Field | Behaviour |
| - | - |
| Name, avatar | The avatar is generated from the name; "Re-roll the gremlin" picks another. |
| Role | Free text; under it the handle (`eng-manager`) that rules are addressed to. |
| What it does | The description the lead reads to decide when to call this subagent; said so under the field. |
| Disciplines | Tags; with a link "See what Gasket is told" to the effective context for that agent. |
| Model, effort | Two selects of what the team's harness is offered by the credential it runs on, and a line under them naming the source ("What mira-mbp's Claude Max offers oh-my-pi."). *The harness's own* stores nothing. A value the credential does not offer is not in the list, so it cannot be chosen; one an agent already holds is shown as the selected option marked ("Opus 5.5 · not offered by Claude Max on mira-mbp"), the field in the error state, Save off, and the sentence "Claude Max on mira-mbp does not offer Opus 5.5. Pick one it offers, or the team's runs do not start." Nothing is swapped for it. Effort follows the model: Haiku 5.5 has no high effort, and choosing it returns the effort to the harness's own with a line saying so. A refusal on save keeps the form and says "Nothing was changed." No credential yet: both selects hold only the harness's own, with "Core team has no credential for oh-my-pi yet. Models can be chosen when it has one." A failed read keeps the stored values, read-only, with **Try again**. The issue's model and effort chips open the same two selects for that issue only ("For GRM-142 only. The team keeps Opus 5.5 · high."). A run whose model the credential cannot provide does not start: the issue carries "Claude Max on mira-mbp does not offer Opus 5.5." with **Change the model** (6.11, 17.19). |
| Tools | Checkboxes. Where the harness cannot enforce a limit, the row is marked "Not enforced by oh-my-pi" and a notice says what that means: the limit is written into the subagent's instructions, but the harness will not stop a call (CTX-17, AGT-18). |

Changes are saved explicitly ("Save", "Discard") and "apply from the team's next run"; a run in progress keeps the roster it started with.

**Hiring** (ORG-1, ORG-2, TEAM-18). Hiring is putting a template somewhere in the organization: into a project, under a team. The dialog is opened from a project (its page, its row in the sidebar, the By project view), from the chart, or from a template, and its title names the project: "Hire into Gremlet". Three steps:

1. *Template*: the project, changeable, with what it means ("The team works only in this project: in checkouts of gremlet/gremlet, on this project's issues, under its rules."). **Reports to**: nobody ("it reports to you") or a managing team, preset to the team that staffs the project. Then, under **Start from** on the left, **Blank team** first (below) and the organization's templates. Each template says who is in it, and is marked **Tree** if it hires more than one team; otherwise it shows how many teams of this project came from it ("3 here"), or whether it is built in or the organization's own. On the right, **This hires** shows what the selected template creates before anything is created: one team, or the managing team with each kind of team under it and its range. A sentence under it counts: "2 teams now, in Gremlet, reporting to you. Management may hire the rest on demand, inside these ranges, without asking." Below the list: **From a file**, which reads a template file and shows this same preview before anything is created, then hires from it directly; the same file can be imported into the library afterwards, in Settings → Templates, which is the second way in.
2. *Setup*: name; **harness** ("Every agent of the team runs on it."); runs on (a worker or pool, with free slots; the project's default pool is offered); responsible member ("Usage is counted against this person."); in a project with a repository, **Repository**: write, read or none, each with what it allows, preset from the template ("The template says write. Only a person changes it later, and a change applies from the team's next run."); budget. If the worker or pool has no credential for that harness, neither a login nor the organization's key, a warning says so and links to the fix: "The team can be hired now, but it cannot run until this worker is signed in to Codex CLI or the organization has a key for it." For a tree, the same choices apply to every team hired now and later, and the help under each field says so.
3. *Review*: the team and its template; the project and where the team will work; the roster with avatars; harness and worker; who pays; the budget and the project budget it sits inside; one **Rules** line ("Rules: …"), the rules that come with the template, with the project's and the repository's rules on top; and the button "Hire Core team 3". For a tree the review lists every team that is created now and every range, so nothing is hired that the review did not show. A line says the team is a copy of the template. Under the review, **Everything this creates** opens the lists that the import preview shows (below): every agent with its harness and model, where it runs and who pays, what each team may do and its repository access, the limits and budgets it sets, the secrets it will ask for, and the defaults Gremlet applies where the template states nothing. A problem is a line of those lists with a warning mark: "Codex CLI on atlas · Nobody is signed in there yet".

**A blank team** (US-18). "Blank team" is the first choice of the first step: "No template. One agent, its lead." **This hires** then says "One team with one agent, in Gremlet, reporting to you. You name the team, choose its harness and name its lead. Nothing else is created; add subagents in its roster afterwards." A blank team has two steps and no Review, because its form is everything that is created. *Setup* holds, in this order: **Name**; **What it is for** ("The lead reads this at the start of every run."); **Harness** ("Every agent of the team runs on it."), with the workers that have it; in a project with a repository, **Repository**: write, read or none, with write preset ("A blank team starts with write."); **Lead**, its name with its gremlin and "Re-roll"; **Model**, from what the harness offers with the credential the team will run on, written for oh-my-pi as provider / model; **Effort**. One line under the form states the rest (who it reports to, the project's default pool, who is responsible for it, and that it has no budget of its own), and **Change** opens those as fields. The button names the team, "Hire Tools team", and the dialog closes on "Tools team is hired. Write to it and its first issue opens."

The form's states: no worker in the pool has a credential for the harness, which is a warning and not a block ("The team can be hired now, but it cannot run until a worker is signed in to Codex CLI or the organization has a key for it."), with **Sign atlas in** and **Set the key**; oh-my-pi with a model of a provider the worker is not signed in to ("mira-mbp's oh-my-pi login is Anthropic. A model of another provider runs on the organization's key for that provider, or waits."), with **Set the key** and **Change provider**; a name the project already has, under Name with the button disabled ("A team of this project already has this name."); a refusal by the platform, shown as it comes above the buttons with the form kept ("Gremlet did not hire the team. The project is archived. Nothing was created; what you entered is kept."); and sending, with the form locked and the button reading "Hiring…". A project without a repository has no Repository field. Only owners and admins hire, so a member sees no way into the dialog.

**Staffing** (ORG-8 to ORG-12; assumptions in section 17). A managing team can be allowed to hire the teams under it by itself. The setting is the first block of that team's settings, because it is the largest thing the team may do without a person.

| Part | Behaviour |
| - | - |
| Mode | **Only people hire**: the team gives work to the teams it has. **Proposes each hire**, the default: it asks for each team it wants, and nothing is hired until a person approves. **Hires inside the limits**: it hires without asking up to the top of each range and inside every limit of the hiring policy, and asks beyond one. One sentence under the switch says what the chosen mode means. This is the team's mode in the hiring policy: it is set here, and the Hiring mode row of the table below shows it as text. |
| Ranges | One row per kind of team the managing team has under it, taken from its template: "Development teams · in Gremlet · 3 now · at the top of the range", with two numbers, **standing** and **up to**, shown as a chip ("2 standing · up to 3"). The numbers are the template's: the row says which template and version they come from ("From the Product organization template, version 1. The numbers are the template's."), links to it, and has no field. Standing teams always exist. Between the two numbers the managing team hires and dismisses as the work needs. Owners and admins see **Hire one** on each row (A person hires one team, below). A team that was not hired from a tree template has no ranges, and the block says so: "Tools team was hired blank, so it lists no kinds of team to hire. A managing team is hired from a tree template." (specified, not drawn). |
| Budget | "Carved for each hire": each hire carves a budget for the new team from what the managing team has left. When nothing is left, hiring stops and the managing team asks. The figures are in the next block (Budgets along the tree, below). |
| Hired teams run on | The harness and the pool, with who answers for them: "The person responsible for Management is also responsible for a team it hires. A run is paid by the member responsible for its issue, as for any team. If the pool is busy, the hire goes ahead and its first run waits its turn." A busy worker is ordinary queueing. The hire becomes an ask only when the team could never run: the pool has no worker, or no worker there has a credential for the harness. |
| Dismissal | "After a day with no open issue. Only teams hired on demand, and never below the standing number. Their issues, conversations and sessions are kept." The time is the idle time in force in the hiring policy. |

A change applies from the next issue the managing team takes up, and the toast says so. The project shows the same facts from its side: the line at the top of its Teams tab and "who staffs it" in its settings both link here.

For each issue it takes, the managing team gives the work to a free team under it. If none is free and a range has room, it hires another from the template to work in parallel. The hire is a step in the conversation of the issue that caused it, and the new team's first issue says why the team exists: "Sprocket of Management hired Core team 2 for this issue 12 minutes ago: Core team had two issues queued behind GRM-142, and the staffing range had room for one more development team." The inbox's Updates tab gets one line: "Management hired Core team 2 for GRM-144 · On demand, from the Development template · 3 of 3 development teams under Management". Nothing asks the person.

Four more blocks follow Staffing on a managing team's settings, in this order: the budget under it, the hiring policy in force, its hire requests, and what it may do with the teams under it.

**Hiring policy** (ORG-13). People set what managing teams may hire by themselves in Settings → Hiring policy, for the organization. The page is one table with a row per limit: the hiring mode; the most teams hired on demand under one managing team; how many levels of teams may exist below it; hires in a period (a count, and a day, a week or a month); the largest budget one hire may carve (up to four figures, each optional: hours of run time, tokens, runs and cost; a hire must fit each one that is set); the idle time before a hired team is dismissed (a day unless set; the organization and a managing team set it, a project does not); and who answers a hire request (the member responsible for the issue, which is the default, or one named member, who is then the only one to answer). The mode is one of three, and **Proposes each hire** is the default. A member who is not an owner or an admin reads the same table as text, under "Owners and admins set the hiring policy." Its lead states the rule: "What a managing team may hire by itself. A project and a managing team can only be narrower than this, and every hire must pass all three. The check is in the one place a hire is made, so the interface, the API and a team's own tools meet the same limits." Under the table, **Narrower in** lists the projects and managing teams that narrow something, each with what it narrows as chips ("1 level · 4 hires a day · 8 h a hire") and a link to where that is set. The page closes with what a team cannot do: "A team cannot change any of this. A managing team can ask for one hire beyond a limit, and a person answers that one request. Raising a limit is done here, by a person."

The same table is shown where the policy is narrowed, with a column per scope and a last column, **In force**:

- On a project's settings, **Hiring into Gremlet** starts with a switch, "Managing teams may hire into this project" ("Off: only people hire here. A managing team that tries is refused and told why."). That switch is all a project can do to the mode (D62). The table under it has the organization's column and the project's.
- Under Staffing on a managing team, **Hiring policy in force** has three columns: the organization, the project and the team.

A cell of the scope being edited is a field whose placeholder is "as above"; the other scopes' cells are read as text. In force is the value a hire actually meets, with the scope it comes from in its column, and, where the limit counts something, where the count stands ("4 · 1 now"). Under 760 px only the limit, the scope's own column and In force are shown. A value looser than the scope above is refused: the field keeps what was typed, is marked invalid, and says under it what the scope above holds ("Gremlet HQ says 6. A project can only be narrower: choose 6 or fewer."). Nothing is saved for that row, and the other rows save.

**Budgets along the tree** (ORG-14). **Budget under Management** opens with the ceiling as a choice of two. *The project's budget* is the default: "Management staffs inside Gremlet's budget of 55 h of run time a week. Each hire carves a part of it for the new team." *Its own ceiling* gives the managing team and every team under it a number of hours of their own, inside the project's. One stacked bar shows the whole in four parts with a legend: used by its teams, carved to them and not yet used, used by the managing team itself, and **left to carve**, which is the figure the next hire is checked against. A table lists each team below: what it holds, what it used this week as a bar with its figure, a note where one is needed ("Returns to Management when it is dismissed"; "From Launch's budget, its own project") and **Change**. The block ends with the rule: "What a team's children hold never adds up to more than the team holds. Management can carve and take back budgets below it; it cannot raise its own." The chart shows the same figures on every node and, folded, on the branch.

**What a managing team may do below it** (TEAM-19). The last block states one rule in two columns. May: create issues for the teams under it and give or move an issue among them; read and comment on their issues and sessions; pause and resume their runs; dismiss the ones it hired on demand; carve and take back their budgets inside its own. May not: change what they are allowed to do, their harness, who is responsible for them, or who they report to. A sentence under it covers the tree across projects and visibility: "The same rule holds for every team under it, in any project: Launch team is in Launch and still answers to Management. It sees only what Mira Kovač may see."

**Teams hired on demand.** Such a team is an ordinary team: it has a page, a queue, a roster and a budget, and a person can talk to it. Three things mark it.

- A small bolt follows its name in the sidebar, and an **On demand** chip is on its card and on its chart node.
- Its page opens with a banner: "Hired on demand. Sprocket of Management hired this team 12 minutes ago for GRM-144, inside its staffing range. Hire request H-6. It is dismissed after a day with no open issue." The request's number is a link to the request that made the team, and that request links to the team (ORG-15). The banner has two buttons for owners and admins, **Keep this team** and **Dismiss** (both below). A member sees the banner without them.
- When it is dismissed it leaves the sidebar and the chart and moves to **Dismissed** on its project's Teams tab: "Docs team · Writing template. Hired on demand on Thursday, dismissed on Friday after a day with no open issue. It finished LCH-3 and LCH-5; their conversations and sessions are kept." **Hire again** opens the dialog of a person's own hire (below), whose card says what it brings back. Its issues keep their links to it.

**Keeping.** **Keep this team** makes the team a standing team: it is no longer dismissed when idle, and its managing team can no longer dismiss it. Nothing turns a standing team back, so Keep asks first. The dialog, "Keep Core team 2?", says: "Core team 2 becomes a standing team. It is no longer dismissed when idle." "Management can no longer dismiss it. It still reports to Management and takes its work." "This is not undone. A standing team that is no longer wanted is archived." A team above the top of its range is not kept (ORG-10), and the dialog says why with its button disabled: "Core team 2 is above the top of its range. Management has 4 development teams and the range is up to 3. A team above the range is not kept: it stays hired on demand."

**Dismissing.** A team hired on demand is dismissed by its managing team, by the platform after the idle time in force, or by an owner or admin with **Dismiss** in the banner. The dialog, "Dismiss Core team 2?", says what happens, line by line: the team is archived with its agents, leaves the sidebar and the tree, and moves to Dismissed on its project; its budget of 8 h a week returns to Management; its issues, conversations and sessions are kept and can be read; hiring this kind of team again brings it back, with its memory. Teams hired on demand under it go with it and are named ("Dismisses 2 teams: Core team 2 and Docs team under it."). Two refusals are shown in the dialog with the button disabled: the team has work ("Core team 2 has work. It has 1 open issue, GRM-144, and a run going on it. Finish, move or stop them first."), and a standing team is under it ("A standing team is under it. Tools team reports to Core team 2 and is a standing team. Archive it, or change who it reports to, first."). A standing team has no Dismiss; it is archived.

**Hire requests** (ORG-15). Every hire by a managing team is a request with a number ("H-7") and a state. The states use the status words and colours that exist:

| State | Means | Drawn as |
| - | - | - |
| Draft | The managing team is still writing it. A person can read it and has nothing to answer: "Sprocket is still writing this request. There is nothing to answer until it is submitted, and it may change." | Todo |
| Waiting for a person | It passes a limit, or the team only proposes. | Needs you |
| Waiting for a worker | No worker could run the new team. The managing team has asked for one (The capacity ask, below) and submits the request again when that is answered. The card says "Nothing can run this team yet." and has nothing to approve. | Needs you |
| Ready | The team exists and its harness has answered on its worker. Inside the limits and in the automatic mode a submitted request is ready at once and nobody is asked. A request that brought a dismissed team back says so: "Ready. Docs team is back, with its memory and its earlier issues." (specified, not drawn). | Done, with "Open Core team 2" |
| Denied | A person said no, with or without a reply. Nothing was hired. | Blocked, with who denied it and what they wrote |
| Denied, nobody answered | It waited for a person until the approval expired. "Nobody answered in time. Nothing was hired. Management can ask again." | Blocked, with the word Denied |
| Refused | The platform refused it when it was submitted, for one reason (Refusals, below). Nothing was hired. | Blocked, with the word Refused |
| Failed | A person approved it and the hire itself failed. "It was approved, and the hire failed." with the reason. Nothing was hired, and the managing team can ask again. | Blocked, with the word Failed |
| Withdrawn | The managing team took it back, with its reason. Nothing was hired. | Canceled |

A request that waits is a card on the issue it is for and in the inbox of whoever answers it: the member responsible for that issue, unless the hiring policy names a member. Only that person answers. Anyone else who opens the card reads its facts and who it waits for: "Waits for Mira Kovač. She is responsible for GRM-120, so only she answers. An owner or admin can take the issue over and answer." When the policy names the member, taking the issue over changes nothing, and the card says that: "Waits for Tomás Herrera. The hiring policy names him to answer hire requests, so only he answers. Taking the issue over does not change that." The card shows everything the hire will create, and nothing is created that the card did not show. It shows all of its facts wherever it appears, also in the phone's inbox, where other cards show their first three:

| Fact | Example |
| - | - |
| Head | Hire request · H-7 · revision 2 · Management · Waiting for a person |
| Title | Hire "Development 4" into Gremlet |
| For | GRM-120, with its title, then the reason: "GRM-138 and GRM-139 wait on Web team, and Core team and Core team 2 are busy." |
| Brings back | Only when the hire brings a dismissed team back, after For: "Docs team, dismissed on Friday, with its memory and its earlier issues. No new team is made." |
| Team | From the Development template, version 2. Reports to Management, works in Gremlet. |
| Creates | Only when the hire makes more than one team: a line per team with its place ("Support desk · the managing team", "Triage 1 · under Support desk"), ending "All of them are hired on demand." |
| Agents | A line per agent: role, harness, model and effort ("Developer · Claude Code · Sonnet 5.5 · high") |
| Runs on | atlas, what kind of worker it is and how it isolates, free slots, and that the harness is installed there |
| Responsible | Mira Kovač, as for Management |
| Pays | Mira's Claude Max: she is responsible for GRM-120, where this work comes from |
| May do | At most what Management may: free inside its workspace; asks before it merges, publishes, sends, deploys or deletes. It cannot hire: its template lists no teams under it. |
| Repository | Write access to gremlet/gremlet. On atlas it takes turns with Core team 2 on the one shared checkout. |
| Budget | Carves 5 h a week from what Management has left. It returns when the team is dismissed. |
| Afterwards | Dismissed after a day with no open issue. No limit moves. |
| Counts against | Every limit the hire counts against, one line each with its figure and a check, or a warning on the one it passes: "Development teams under Management · This would be the 4th. It is why Management asks. · 3 of 3". Then: teams hired on demand under Management 1 of 4, hires today 1 of 4, levels below Management 1 of 1, largest budget for one hire 5 of 8 h, budget Management has left to carve 5 of 5.6 h. |

**Approve** hires that one team and moves no limit. It needs the second press ("Hire Development 4"), because the new team's runs spend money and subscription capacity (4.5). The Pays line names that person: the member responsible for the issue the work comes from, as for any run. **Deny** sends the managing team back to the teams it has. A typed reply can go with either answer. A reply that asks for changes goes back to the managing team, which may send a revised request; the revision's card says what came before ("You denied revision 1 at 10:41 and wrote: 'Not on a laptop. Put it on atlas.' Sprocket changed where the team runs and sent it again."). The card states that a retry is safe: "Approving twice never hires twice: the request makes one team." After approval it says that the team is being hired and that the request is ready once the team exists and its harness answers on the worker. While the request waits the work waits in an existing team's queue, and its status sentence says what it waits for. The same card serves any hire that has to ask, for example in an organization whose approvals set "Hire a team" to "Asks first".

**Refusals.** The platform checks a request when it is submitted, whoever submits it, and refuses with one reason. The card says "Refused." and one sentence for the reason, ending "Nothing was hired."; the History names the reason in a few words.

| Reason | The card says |
| - | - |
| The team's mode is Only people hire | "Management may not hire: its hiring mode is 'Only people hire'." with a link to Staffing of Management |
| The project takes no hires | "Gremlet takes no hires by managing teams." with a link to Hiring into Gremlet |
| A team of this kind is free | "Core team 2 is this kind of team and is free. The work goes to it instead." The team is a link |
| Every login is inside a limit window | "Every login that could run the new team is inside a limit window. Hire again after it resets, at 16:00." |
| More than the managing team has left | "The budget asked for, 8 h a week, is more than Management has left to carve: 5.6 h." |
| Above the largest budget for one hire | "The budget asked for, 10 h, is above the largest one hire may carve: 8 h, set on Management." |
| The managing team has no template | "Management was hired blank, so it lists no kinds of team to hire. A managing team is hired from a tree template." |
| The template lists no such team | "Management's template lists no such kind of team." |
| The managing team is archived | "Management is archived." |

**The capacity ask.** When no worker could run the new team, the request waits and the managing team raises an ask. It is a manual step for the member responsible for the issue the managing team is working on, drawn as a card of its own: the head "Cannot hire yet · Management"; the title "No worker can run a Development team"; what is missing in a sentence ("It would run on oh-my-pi in the pool laptops. No worker there is signed in to oh-my-pi, and Gremlet HQ has no key for it."); **To clear it**, with three links (Sign a worker in · Set a key · Pair a worker); and **Then**: "Press Done. Management asks again, and the request goes on from where it stopped." The answer is that of any manual step: an optional note and **Done**, with "Answering starts a run so the team can continue." Its states: waiting; answered ("You marked it done at 14:20. Management is asking again."); asked again because still nothing can run the team (a new card that opens with "Still nothing can run it."); and a viewer who does not answer it ("Waits for Mira Kovač. She is responsible for GRM-120, the issue Management is working on, so only she answers. An owner or admin can take that issue over."). The card is in Needs you in the inbox, on that issue, and under the request's card in the request's dialog. While it waits, the request's card says where the team would run and that nothing there can run it yet, in place of a worker with free slots.

**A person hires one team.** Owners and admins hire one team of a range with **Hire one** on its row, and bring a dismissed team back with **Hire again**. The dialog, "Hire a Development team under Management", opens with "You hire it yourself, so nobody is asked. Everything it creates is below, and nothing is created that is not shown." It holds the budget to carve (hours of run time a week), the issue the hire is for, which may be left out, and the request's card as a preview: all its facts and limits, no Approve and no Deny. The button names the team: "Hire Development 4". A team a person hires is a standing team (ORG-10), and the dialog says so; the card's Afterwards line reads "A standing team, because a person hires it. It is not dismissed when idle, and Management cannot dismiss it." Its states: a limit is passed (the limit's line carries the warning, and under the card: "This passes a limit. You are the one who would be asked, so it goes ahead when you press Hire."); refused for any reason of the table above, shown in the dialog with what was typed kept ("Gremlet did not hire the team. … Nothing was hired; what you entered is kept."); nothing could run the team, which for a person is a refusal with the three links of the capacity ask; sending; a hire that makes more than one team; and a hire that brings a team back.

Requests are not a place of their own in the navigation. Under Staffing, **Hire requests** lists the managing team's requests of the week, each in three lines: the name of the team with the state; the project, the issue it is for and the age; the reason. It ends with "Every hire by Management is a request. Inside the limits it is ready at once and nobody is asked. Beyond a limit, or when Management only proposes, it waits for a person." A row opens the request in a dialog: the same card, with buttons only if it waits for the viewer, and under it the **History** with times (drafted, submitted, denied with a reply, revision 2 submitted, ready).

**Templates** (ORG-2). A template is a team without a project: a lead, a roster, the rules the team owns; no secrets and no memory. Its routines join it when routines exist (section 14): a template carries none in the first release. A template can also be a **tree**: a managing team's template, and under it other templates taken by reference, each with a range. The range says how many teams of that kind stand from the start and how many the managing team may reach by hiring on demand ("1 at the start · up to 3"). "Product organization" is the built-in tree: a Management team with Development teams (1 to 3) and Writing teams (0 to 1) under it.

Templates belong to the organization and live in Settings → Team templates, which is a browser: the templates on the left (built in, the organization's own, and trees marked **Tree**), the selected one on the right. The right side shows the tree the template hires, exactly as the hire dialog will show it, a paragraph on what the ranges mean, where the template is hired now ("Hired as Management and the 4 teams under it"), and **Hire…**, **Export** and "Import a template file". A tree is one managing team with templates under it, composed from the templates that exist and changed one level deep (below); an editor for deeper trees comes later (section 14), and the browser says so. A template is made from a team: team Settings → "Save as a template". Hiring makes a copy. A later change to the template does not reach teams already hired from it, and a team's Settings say which template it came from. This is how one kind of team exists in several projects: one template, one team per project, each with its own queue, memory and budget.

**A template's versions and child entries** (ORG-2, ORG-3). A template is known by its **slug** ("development"), which is what a file or a tree names, and it has **versions** numbered from 1. A version never changes once it is published. Hiring takes the current one; older versions stay because teams and trees were made from them. In the list each template carries its version and where it came from: **Built in**, **Yours**, **Imported**, or the mark **Tree**. The selected template shows three things under its name and version:

- **The tree it hires**, or "It hires one team". Under the managing team there is one row per **child entry**: the template it names, the version it pins ("version 1", with "version 2 exists" when that template has a newer one), the project its teams work in ("in the parent's project" or "in a project of its own"), and the range. A newer version of a child is used only when the tree is published again with it.
- **In it**: what the template's own team is. What it is for; its harness; the lead and each subagent with role, model and effort; its repository access; what it may do (whether it hires, and what it asks before doing); the rules it owns, by name; and what is never in a template: "Secrets, memory, issues and sessions, a worker, a budget, who pays."
- **Versions**, newest first, the current one marked, each with when it was published and what was made from it: "Hired as Core team and Web team. Pinned by Our organization, version 3."

A built-in template is read-only, and its menu offers only **Save a copy**. On one of the organization's own trees, **Change the tree** turns the child entries into a form: for each entry its version, how many stand at the start, up to how many, and where they work, with **Remove**; and a last row, "Add a team under it", with a template and its range. Changes collect in a bar, and nothing changes until it is published: "2 changes are not published. Writing teams go up to 2, and Development is pinned at version 1. Publishing makes version 4 of Our organization. Teams already hired keep the version they were hired from.", with **Discard** and **Publish version 4**. An entry that cannot be published is refused in place, with Publish disabled: "A template cannot be under itself. Our organization would hire Our organization, without end."; "Up to is lower than at the start. 2 teams stand from the start, so up to must be 2 or more." A tree is changed one level deep here: "Deeper trees come as a file until their editor arrives."

**Saving a team as a template** is a dialog from the team's Settings. For a team hired from a template it asks which of two. **A new version of Development**: "Version 3. It becomes the one hired from now on. Teams already hired from Development keep the version they have." Or **A new template**: a name, and under it the slug it gets ("In files and in trees it is known as core-team."); a slug that exists is refused under the field: "A template is already known as core-team. Choose another name." A team hired blank has only the second. Then two lists. *What goes in*: the lead and its subagents with their names, roles, models and effort; the harness and the disciplines; the team's instructions and the rules it owns; its repository access; and, for a managing team, that it may hire, with the child entries of its template as they are. *What stays out*: secrets and logins; memory, issues, conversations and sessions; its worker, its budget and who is responsible for it; and the teams under it ("A tree lists templates, not teams: add them as child entries on the template."). The button says what is made: "Save as Development, version 3". There are no drafts: saving publishes.

**Export** is a small dialog that names what the file holds before it is made: the template at its current version and every template it refers to, each at the version the tree pins; the rules they own, as files; the names of the secrets it will ask for. And what is never in it: the value of any secret; accounts, logins and members; memory, issues and sessions. The file is named after the slug: `product-organization.gremlet-template`.

**Archiving a template** is in its menu and asks once: "Writing leaves the list of templates to hire. Teams hired from it keep working as they are. Product organization and Our organization pin one of its versions. They keep hiring that version. It can be brought back from Archived in the list." Archived templates sit under **Archived** at the foot of the list, greyed, each with **Bring back**. A member reads all of the browser and has no Hire, no menu, no import and no Change the tree.

**Importing a template** (ORG-16). "Import a template file" in the browser and "From a file" in the hire dialog open a preview before anything is created. Its header names the file. On the left is the tree the file describes, drawn as the browser draws a tree, with the range and the project on each branch ("Triage team · in Support · 1 at the start · up to 3"). On the right is everything it brings, in seven lists:

| List | Holds |
| - | - |
| Templates it brings | Each template with its version, and whether it is new here or already here and the same. |
| Agents | Each agent: its template, role, harness, model and effort. A model the file does not state reads "not stated". |
| Where it runs and who pays | The worker or pool with its free slots; the responsible member, "chosen when you hire". |
| What the teams may do | For each template: whether it may hire and in which mode, its repository access, what it asks before doing. |
| Limits and budgets it sets | Every range, every budget, the largest budget for one hire, the idle time before dismissal. |
| Secrets it will ask for | By name, with when each is asked for. A file never holds a value. |
| Defaults Gremlet applies | Everything the file did not state and Gremlet has to fill in, each with the value it gets ("Model of the two Triage responders · The harness's default model"). "The template did not state these. Nothing else is filled in, and each stays marked as a default on the team." When the file states everything, the list says so in a sentence. |

Importing adds templates and hires nothing: the buttons are **Add 2 templates** and *Add and hire…*, which continues in the hire dialog, whose review shows the same lists resolved for the chosen project. A file whose tree asks for two versions of one template, or in which a template contains itself, is refused. The dialog names each problem in words ("Two versions of one template. Support desk asks for Development version 3, and its Triage team asks for Development version 2. A tree uses one version of a template."), creates nothing, keeps its button disabled, and says what to do: "Fix the file where it was exported and import it again." The mark of a default on a team's own settings afterwards is specified by this sentence and not drawn.

The dialog has four more states. While the file is read: "Reading the file and working out what it brings. Nothing is created." A file that cannot be read says which of three it is and creates nothing: "This is not a template file. A template file ends in `.gremlet-template` and is made by Export in Team templates."; "This file is damaged and cannot be read"; "This file was made by a newer Gremlet. Update this one to import it." Its button is **Choose another file**. After **Add**, the same dialog says what happened: "Added Support desk, version 4, and Triage, version 2. Development, version 2, was already here and was not changed.", and "Nothing was hired.", with **Open Support desk** and **Hire…**. When something changed here between the preview and the press, nothing is added: "Something changed here since this preview. Development now has version 3, published a minute ago by Tomás Herrera. Nothing was added, because what would be added is no longer what you were shown.", with **Preview again**.

**Repository access** (TEAM-20, WRK-27). A team has write, read or no access to its project's repository, and several teams can share one copy of a large repository because of it.

- *At hire.* The Setup step's Repository field, preset from the template. The review and the hire request state it.
- *Afterwards.* A block in the team's settings names the repository and offers Write, Read and None as three buttons, with what the chosen one means under them ("Builds and tests the code but cannot change the repository: no commit, branch, push or pull request, and no push credential. Build and test output goes to its scratch space at /scratch. It reads a copy pinned to one revision for each run, so it never sees another team's half-done edits."). Its header says "Only a person changes this". After a change a line says when it holds: "Applies from Core team's next run. The run in progress keeps the access it started with." A row **One agent with less** names agents of the roster whose access is narrower than the team's ("Snag (QA): read") and states the limit of that where the harness cannot enforce it (D39): "oh-my-pi cannot tell which subagent wrote a file, so on this team the narrower access is an instruction, not a lock."
- *Wherever a team is shown.* A chip, **Reads only** or **No checkout**, on its card and on its chart node.
- *In a run.* A team that only reads is told so at the start of each run, with its scratch path. A write it still attempts is a refused step in the work block ("edit crates/gremlet-server/src/pairing.rs · refused", with the output "Read-only file system: Management has read access to gremlet/gremlet"), followed by a notice: "The edit was refused and nothing changed. Management reads gremlet/gremlet and cannot change it; it was told so at the start of the run, with its scratch path." with a link to the setting. The team says what it did instead ("I cannot change the repository, so I left it as a review comment for Core team instead of fixing it myself.").

A team that reads never waits for a checkout: it reads a copy of its own at the revision it reviews (6.10).

**Pause and resume** (TEAM-9, GOV-9). Pause a team: "Its run on GRM-142 stops now, after saving the session and the workspace. Nothing new starts until someone resumes the team." Two facts: the queue stays as it is; answers to waiting issues are kept and read after resume. Reversible, so the dialog is short and the toast offers Undo. The paused team's gremlin is asleep everywhere it appears. **Pause project**, on the project page, pauses every team of that project the same way with one Undo. **Pause all teams** (Settings → Security, More on the phone, the palette) lists what stops and what is held and uses the destructive button; while it is in force a banner on every screen says who paused and when, with "Resume all".

**Which of Gremlet's tools it holds** (MCP-2) is a block of a team's settings, after What it may do without asking. That block says what a team asks a person about first. This one says which groups of the platform's own tools its lead is given at all. Under the heading: "Its lead gets the tools of every group that is ticked, from the team's next run. Every team holds `issues` and `delegation`." Then a checkbox for each group the platform grants, with its name and what it opens: `pull_requests`, `projects.manage`, `teams.manage`, `staffing`, `budgets.manage`, `workers.read`, `usage.read`, `routines.manage` and `plugins.propose`. A team with access to its project's repositories holds `pull_requests` through that access, so its box is ticked and is no control: "Comes with its repository access (write)." or "Comes with its repository access (read): the reading tools only." A group that nothing asks for yet says "No tool uses it yet." A tick acts at once and says so, "Core team holds staffing from its next run."; where the settings are saved as one form, it is saved with the form. The block has no field for a scope, and a grant is written without one: the platform refuses a grant that carries a scope. A grant that was stored with one earlier shows it as not limited, "Stored with a scope, “team:core”. The scope limits nothing: the team holds the whole group.", and is written without it the next time the grants are saved. A member reads the block with no control, under "Owners and admins choose this." (17.17, rows 191 to 193.)

**Move to another worker** (TEAM-10, WRK-12, US-22). One dialog moves a team with all its open issues, or one issue. It is a preflight, not a form: before anything changes it says what stands in the way and what will happen to each issue. It follows the platform's operations for a move, `relocation.preflight`, `relocation.start`, `relocation.get`, `relocation.list` and `relocation.cancel`. Section 17.11 says where the drawing was amended to them, and 17.14 where the build stands.

*Who.* Owners, admins and the team's responsible member see the action. An issue's own responsible member may move that one issue, and not its team. Everyone else reads who can, where the action would stand: "Owners, admins and Tomás Herrera, who is responsible for Web team, can move it.", and on an issue "Owners, admins, Tomás Herrera, who is responsible for Web team, and the member responsible for GRM-142 can move it." A move starts from the team's header (**Move**), from Where it runs in the team's Settings, from an issue's menu and the worker chip in its composer, from the status line of an issue whose worker is offline, from the cause that names an offline worker, from the workspace dialog, and from each team on an offline worker's page.

*Before the start.* The title names what moves, "Move Web team to another worker" or "Move GRM-142 to another worker", and under it "Now on tomas-mbp."

1. **Move to** is one select with the workers and the pools. An option reads "atlas · shared server · containers" or "mira-mbp · Mira Kovač's computer · worktree". Every one of them can be chosen: what a target cannot take comes back from the check as a cause, in the platform's words. Until something is chosen: "Choose a worker or a pool. Nothing changes until you start the move."
2. Choosing a target checks it: "Checking atlas…". A check that fails says "The check did not finish. Nothing was changed." with **Check again**.
3. **Before it can move** lists every cause in the platform's own sentence, with the one action that clears it when the reader may take it, or who can: "Owners and admins can clear it. They are asked when you start the move." With no cause: "Nothing stands in the way of this move."
4. **What happens to each issue** has one row for each open issue: its key and title, then one sentence. "Running. Its run stops at the end of its current step and continues on atlas, in the same session." "Not running. Its workspace is restored on atlas at its next run, in the same session." "Has not run yet. Its first run starts on atlas." Under it, when the issue was last saved and any file that stays behind: "Saved 14:02 · 1 file stays behind: data/dump.bin, 70 MB". An issue whose session does not continue on the target ends its sentence with "Starts a new session." in place of "in the same session", and gives no reason: the plan for an issue says only whether its session continues or a new one starts. A team with no open issue reads "Web team has no open issue. Only where it runs changes."
5. Two notes appear when they apply. The source is offline: "tomas-mbp is offline. The move uses what the platform last saved, shown for each issue. Work on tomas-mbp after that is not moved." The target lacks the repository: "atlas does not have gremlet/gremlet yet. It fetches it first, and Web team keeps running on tomas-mbp until atlas is ready."
6. Four facts close it. **Travels** and **Stays behind** are the platform's own two sentences, shown as they come. **Not on a worker**: "The session, the roster, the rules and the memory are kept by the platform, so they are there on any worker. A login never travels: runs on atlas use its own login for Codex CLI or the organization's key." (D67). **While it moves**: "Web team is held only for the cut-over, while each workspace is saved. Until then it keeps running on tomas-mbp."

The twelve causes, and what each does to the button. The sentence is the platform's and is shown as it comes. The client adds the button for the action a cause carries when the reader may take it, a link to the issue a cause is on, or who can clear it:

| Cause | The platform's sentence | Action | The move |
| - | - | - | - |
| `credential_missing` | "The target has no login for Codex CLI that can serve the team, and the organization has no key for it. Sign the target in, or set the organization's key; the move goes on by itself once one is there." | **Sign in on atlas** when the target is a worker, **Set the organization's key** when it is a pool | starts, and waits |
| `harness_missing` | "The target does not offer Codex CLI at a version the team accepts." It covers a harness that is not there and one that is too old. | none | refused |
| `no_worker` | "The placement rules do not let the team's runs go to the target." | none | refused |
| `worker_offline` | "The target worker is away." | none | refused |
| `container_runtime_missing` | "The target is shared and does not run attempts in containers; a shared worker never runs a team's work on its host." | none | refused |
| `existing_checkout_unlinked` | "The workspace policy on the target works in a member's own checkout, and the target has no linked folder for the project's repositories." | none | refused |
| `personal_worker` | "The target is another member's personal worker; only its owner, or an owner or admin, moves work there." | none | refused |
| `worker_removed` | "The target worker was removed." | none | refused |
| `git_operation` | "A checkout of the issue's workspace is in the middle of a rebase (as of its last checkpoint); finish or abort it on its worker, then move." One cause for a merge, a rebase, a cherry-pick and a revert. | Open GRM-139 | refused |
| `shared_checkout` | "The project's checkout on the issue's worker is in use by an issue that does not move; move when it is free, or move that issue too." | Open GRM-138 | refused |
| `already_moving` | "The team already has a move under way (rel_01a2344f0c7e7b1d9a3e5c6f8a9b0c1d); wait for it, or cancel it with relocation.cancel." | Show the move | refused |
| `already_there` | "The work is on the target already." | none | refused |

The button names what moves: **Move Web team and its 5 open issues**, or **Move GRM-142**. A cause that refuses turns it off, and the footer counts: "1 thing stands in the way." With only a missing credential the button reads **Move once this is cleared** and the footer says what pressing it does: "The move waits for this. Web team keeps running on tomas-mbp until atlas has a credential, and then moves by itself." After a sign-in in place the check runs again.

*After the start* the same dialog shows the move, "Moving Web team to atlas" and "Started by you at 14:06.", as four steps with the product's status icons. It can be closed at any time: "You can close this. The move goes on, and the team's page shows it."

| The move is | The step that works | It says | Footer |
| - | - | - | - |
| Waiting for a credential | A credential for Codex CLI on atlas | The move's own sentence as it comes, "The target has no login for Codex CLI that can serve the team, and the organization has no key for it. Sign the target in, or set the organization's key; the move goes on by itself once one is there.", then "Web team keeps running on tomas-mbp. The ask is on GRM-138.", where the key is a link to the issue that carries the ask. No name and no time: an ask moves between people, and either would go stale. | **Cancel the move** |
| Fetching | Repositories on atlas | "atlas is fetching the project's repositories. Web team keeps running on tomas-mbp until atlas is ready." | **Cancel the move** |
| Cutting over | Cut-over | "Web team is held while each workspace is saved on tomas-mbp.", and each issue: "Saved 14:09" or "Waiting" | "It cannot be cancelled now: the cut-over has begun." |
| Done | none; the title is "Web team moved to atlas" | Each issue: "Run 4 started on atlas, in the same session", "Restores on atlas at its next run" or "Runs on atlas from its first run". Under each issue, what tomas-mbp does with its copy of that issue's workspace (below). | Close |
| Done, one issue left behind | none | That issue's row is marked failed, with the platform's reason: "Did not move: a merge is in progress in its workspace on tomas-mbp." | Close |
| Done, from an offline source | none | "tomas-mbp was offline, so the move used what was last saved. Not moved: work on tomas-mbp after 13:58." | Close |
| Failed | none; the title is "Web team did not move" | "The move did not happen. atlas went offline at 14:08, before the cut-over. Web team still runs on tomas-mbp, and nothing was changed." | **Check again** |
| Cancelled | none; the title is "The move was cancelled" | "You cancelled the move at 14:07. Nothing was moved, and Web team runs on tomas-mbp." | Close |

Cancelling asks nothing: until the cut-over a cancelled move changes nothing.

*The source's copy.* A finished move says for each issue what its source does with the copy it still holds, in one line under the issue, from the copy's state. None, for an issue that had no workspace on a worker: no line. Kept: "tomas-mbp keeps its copy until this issue has run on atlas, 8 Dec at the latest.", with the date the platform gives. Released: "tomas-mbp was told to delete its copy." Handed over, when a run of the issue went back to the source after the cut-over: "A run of it went back to tomas-mbp, so the copy there is its workspace again." An issue that moved with its last save, because its source was away or did not save in time, reads instead: "Newer work may still be on tomas-mbp. It keeps its copy until 8 Dec."

*Outside the dialog.* While a move is not finished, a banner on the team's page, or on the issue for a move of one issue, says where it stands, with **Show** and, until the cut-over, **Cancel the move**: "Web team is waiting to move to atlas.", then the move's own sentence, "Until then the team keeps running on tomas-mbp." and "The ask is on GRM-138." with the same link; "Web team is about to move to atlas. atlas is fetching the project's repositories. The team keeps running on tomas-mbp until atlas is ready."; "Web team is moving to atlas. It is held for the cut-over: 2 of 5 issues are saved." A finished move keeps a banner only when something was left behind: "Web team moved to atlas at 14:09, without GRM-141. A merge is in progress in its workspace on tomas-mbp."; "Web team moved to atlas at 14:09 from what was last saved. tomas-mbp was offline, and work on it after 13:58 was not moved."; "The move of Web team to atlas did not happen. atlas went offline at 14:08. Web team still runs on tomas-mbp." Otherwise the team's Settings keep it under Where it runs, as **Last move**: "From tomas-mbp, by Mira Kovač on 1 Dec at 14:09." with Show. The ask for the credential is a step by hand on the issue that moves, or on the team's first open issue. Whoever answers that issue's asks gets the card the inbox already has (section 6.2): "A move of this work to another worker waits for a credential: …", ending "Mark this step done once it is set; the move also goes on by itself as soon as it is."

*On the issue.* During the cut-over the status line reads "Moving to atlas · Run 3 stopped at the end of its step and continues there.", drawn as waiting and with no action, because this hold clears by itself. Afterwards the conversation has one system line: "This issue moved from mira-mbp to atlas at 13:58. Rivet continues in the same session." With a new session the line says so and what the session starts from, and gives no reason: "This issue moved from mira-mbp to atlas at 13:58. Rivet starts a new session there. It starts from the issue, its comments, its deliverables and Rivet's last messages, not from the whole earlier conversation." From an offline source: "This issue moved to atlas at 13:58 from what was saved at 13:41, because mira-mbp was offline. Work on mira-mbp after 13:41 is not on atlas." The first run of a new session says so on its divider: "Run 4 · new session · started by the move · 14:09".

*An issue moved by itself* keeps its own worker until it is moved again or given to another team. Its properties say so under Worker, as **Stays there**: "Moved here by you on 1 Dec. Core team runs on mira-mbp. This issue stays on atlas until it is moved again or given to another team.", and the team's queue marks the issue "on atlas".

### 6.5 Workers

**List.** One row per worker: icon by kind (laptop, server), name, a line "Personal · Mira Kovač · Worktree" or "Server · organization · Containers", state, load ("2 of 3 workspaces" with a bar), harnesses installed, pool. A harness that someone must sign in to is flagged on the row ("Sign-in needed"). oh-my-pi on a worker in containers, while the organization has no key for it, is flagged "Key needed" instead, because nobody can sign in there. The sidebar shows the number of workers online.

**Worker page.**

- Tiles: workspaces in use, CPU, memory, worker version and whether it is the desktop app or the CLI.
- **Harnesses and their logins** (D67, D70). Per harness: version and whether it is pinned, then this worker's one login: "Signed in · Claude Max", "Limited until 16:40", or "Not signed in · runs use the organization's Anthropic API key" (or "· nothing can run" when there is no key), with **Sign in** and **Stop using** for whoever manages this worker's logins: its owner for a personal worker, an owner or admin for a shared one. A harness the machine's user is already signed in to shows as signed in, with **Use this login**, which opens the notice of the sign-in dialog, until the notice is acknowledged. Three more states come from what the worker reports and what the organization allows, and each says what runs use meanwhile: "Sign-in expired" (it was signed in and no longer is) and "Sign-in state unknown" (the worker could not read the login), both with **Sign in**; and, on an oh-my-pi login while Settings → Security forbids such logins (6.8), "Not used: this organization forbids subscription logins through unofficial clients", with **Stop using** and no way to add one. While the worker is offline, **Sign in** and **Use this login** are disabled and the block says "Signing in needs this worker online." oh-my-pi can be signed in to several providers on one machine, and one of them is the worker's oh-my-pi login at a time (D28, D67): the row names the provider in use ("Signed in · Anthropic · Claude Max"), says which others are on the computer, and offers **Change provider**, which opens the provider step of the sign-in dialog. The provider in use is the *chosen* login: the first whose notice was read, until someone chooses another here; Gremlet never changes the choice by itself. The step marks each provider signed in on the computer as in use, notice read, or notice not read yet: one whose notice was read is taken into use at once with **Use this login**, any other after its notice. A team that runs here on another provider's models then runs on the organization's key for that provider, or waits when there is none (6.11); the step says so before the choice, and the row says which teams it holds afterwards. On a worker that runs attempts in containers, oh-my-pi has no Sign in and no provider step, because its login cannot serve a run in a container: the row reads "Organization key only", says that runs there use the organization's key, and gives the way out: add an organization key for oh-my-pi, or run the team on a personal worker without a container. While there is no key the row reads "oh-my-pi needs an organization key in a container", which is also what a run that waits for it says. A sign-in dialog opened for oh-my-pi on such a worker says the same and leads to the key instead of a terminal. **Stop using** says what it does: "Gremlet stops using this login on atlas. It stays signed in on that computer outside Gremlet." Where the harness cannot keep the user's own configuration apart from the login, the block says what of it applies to team sessions on this worker. Everyone else sees the state and who manages it. On a shared worker the block's header says what the notice said: "Every team that runs here uses this login."
- **Repositories and disk.** For a project whose repository is on this worker: the mode in force here as a chip; whether the worker has the repository and when it last fetched; the disk used against the budget ("71 of 120 GB"), as one stacked bar with a legend (the repository's one copy, the checkout or the workspaces, build output kept for the next team, saved work of parked issues, copies for readers); who holds a shared checkout, for which issue and since when, and who waits for it; which revision is being read and by whom; and a row per issue with what it holds ("Holds the checkout", "Reads a copy at 9c41e7a", "Parked: branch and saved work, no directory"). A personal worker that uses its owner's checkout says "Uses ~/code/gremlet as it is. Nothing is cloned." The block links to the project's Workspace tab, where all of it is set (6.10).
- **Running here.** The issues with a workspace on this worker, with status.
- **Limits and labels.** Workspaces at once, pool, labels.
- A personal worker says who may run on it and repeats the statement from pairing: its agents "run as Mira's own user and are not confined to their workspaces. Only Mira's runs are placed here."
- Header actions: **Drain** (take no new runs; the current ones finish), and in the menu Rename, Revoke.

States: *offline* ("Last seen 14:03. 2 runs wait for it." with **Move** on each team that runs there, since one move takes one team or one issue), *draining*, *version behind* ("0.3.0, the platform expects 0.3.1" with the update command).

**Adding a worker** (WRK-3, WRK-20, architecture 4.2). **Add worker** on Workers opens one dialog: "Connect a machine that can run agents for your organization." How a worker is added decides whose it is, so the dialog asks nothing about ownership. An owner or an admin picks one of two cards; a member has only the first and sees no cards.

| Card | Its sentence | What it makes |
| - | - | - |
| **This computer** | "Your personal worker. Your teams run on it, as your user." | A personal worker of the member who confirms the code |
| **A shared Linux server** | "Every team can run on it, each attempt in a container." | A worker of the organization, by an enrollment token |

*This computer, in a browser,* is three steps in the same dialog:

1. *The code.* "The computer becomes your personal worker. Only your teams run there, as your user, and their agents are not confined to their workspaces." (the D34 notice), then "With the Gremlet CLI installed, run this in a terminal on that computer:" with `gremlet worker pair --server 'https://gremlet.example.org'`, "It prints a code and a link. Open the link, or enter the code here.", the field **Pairing code** and **Look up the computer**. A code nobody waits with: "No computer is waiting with this code. It may have expired or been used: run gremlet worker pair again for a new one." Any other refusal is the platform's sentence, or "Could not look up the code. Check it and try again."
2. *Is this your computer?* "The code K7Q4-MXAB belongs to **mira-mbp** (macos · aarch64)." and "Check that its terminal printed this key fingerprint beside the code. If it did not, the code came from another machine: do not confirm it.", the fingerprint; the field **Worker name**, which starts as the host name; a tick, "I am setting this computer up right now."; "Confirming makes it your personal worker. The code expires at 14:20." **Use another code** · **Confirm pairing**, which stays off until the tick is set. The name and the tick are WRK-3's and are drawn ahead of the web client (17.10 row 109).
3. *Paired as your personal worker.* The host name; "Online", or "Start it on that computer with gremlet worker run."; "Check that the terminal printed this key fingerprint. If it did not, the code came from another machine: remove it now."; **Done** · **Remove this worker**, which answers "mira-mbp was removed. Nothing runs on it." The drawing adds one line, "It runs nothing until it is signed in to a harness.", with a link to the worker.

The link the CLI prints opens the same steps as a page, **Pair a computer**, with the code already looked up and **Back to workers** in place of Close. *In the desktop app* the card says "The desktop app pairs this computer for you." and **Pair this computer** opens This computer (section 12).

*A shared Linux server:*

1. "A token adds a shared worker: every team in the organization can run on it, and it runs each attempt in a container. That needs Linux with Docker. For your own Mac or Windows computer, choose This computer: a token would add a worker that never runs anything there." and "Create a token for a machine you trust. It can enroll one worker for your organization and expires after 10 minutes.", the field **Worker pool (optional)** and **Create enrollment token**.
2. The token is never shown, only copied: "With the Gremlet CLI installed on the other machine, save the token in a private file named gremlet-enrollment-token with mode 600. Use a text editor, not your shell.", **Copy token** ("Token copied."), "Run this in the directory containing the token file:" with `gremlet worker enroll --server 'https://gremlet.example.org' --token-file ./gremlet-enrollment-token`, "Delete the token file after enrolling, then run gremlet worker run. You cannot copy the token again after you close this dialog." and "Waiting for the worker…". **Revoke token** is the destructive button.
3. Once the token is used the instructions go and the line reads "Token used. Waiting for the worker to appear…"; while the check fails, "Could not check enrollment. Retrying…". A token that expired or was revoked unused returns to step 1 under "The token expired." or "The token was revoked."
4. "Worker added", the host name, and "Online" or "Registered. Start the worker with gremlet worker run." **Done**.

Each step that fails says which: "Could not create an enrollment token. Try again.", "Could not copy the token. Check clipboard permissions.", "Could not revoke the token. Try again.", "Could not confirm the code. Check it and try again.", "Could not remove the worker. Try again." A button says what it is doing while it works: "Looking up…", "Confirming…", "Creating token…", "Revoking token…".

The earlier drawing also asked, at this step, whom the worker belongs to, its pool and its workspaces at once. The web client asks none of these, and they are gone from the drawing (17.10 rows 110 and 111).

**The sign-in terminal** (AGT-4, D33, D36, D67, D70). A worker is signed in once per harness, through the harness's own flow, by whoever manages its logins. The organization's API keys are not entered here but in Settings → Organization → API keys. The dialog:

1. *Terms.* For oh-my-pi the step opens with the provider, because each provider has its own notice. The list holds every provider oh-my-pi is signed in to on that worker, with the one in use marked, and then the providers it can be signed in to from here. **Read the notice** shows the chosen one's notice. A provider already signed in on the machine is taken into use without a new sign-in, and the step's button is **Use this login**. Then: the harness and the worker, the notice's kind and version ("Provider terms · version 3"; when its text changes the version rises and the person is asked again), the provider's terms in two sentences and the recommendation, the line "Gremlet never sees, stores, or moves this login. It lives where Codex CLI always keeps it on this computer, and it also works outside Gremlet.", and a tick "I have read the provider's terms." On a shared worker the notice adds: "Every member's teams that run on atlas will use this login. The provider treats a subscription as one person's. An API key is recommended for shared workers." For a subscription used through oh-my-pi the notice is the stronger one of D28 (not the provider's official client; the provider may restrict or ban the account): the tick is joined by the provider's name, typed, and the acceptance is recorded. The step's button is **Continue to sign-in**.
2. *Sign in.* A terminal that runs exactly one command, shown above it ("This terminal runs one command, `codex login --device-auth`, and closes when it exits."; `claude auth login` for Claude Code, `omp login` with the provider for oh-my-pi). The harness prints its link and code; two buttons, **Copy the code** and **Open the page**, save the person from selecting text in a terminal. "Nothing typed here is recorded. Closing the dialog ends the command." The terminal closes itself when the command exits, and the harness's row turns to "Signed in". If the command fails, its last lines stay visible with Try again.

When the harness is already signed in on that machine, the dialog has only the *Terms* step, and its button is **Use this login**.

In the desktop app, when the worker is this computer, the same dialog hosts a native terminal and the provider's page opens in the person's own browser.

**Limits.** A limit is a fact about a worker's login or an organization key, observed by the harness. It appears in four places with the same wording and the time it was seen: the issue's context pane, the team card, Usage, and the worker's page. Nobody chooses what happens at a limit (D67): the runs that need the login wait and start again by themselves at the reset, or go to another eligible worker, and the organization's key is never an automatic fallback for a limited login.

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

The issue's Context pane (6.1) is the same information for one run, frozen at the moment the run started. A project's Context tab (6.4) is the same information from the other side: the project's instructions, the rules it owns, and which of its teams each rule reaches. It has no memory, which belongs to a team.

### 6.7 Usage, budgets, limits

**Usage and budgets** opens with one sentence, "What your teams used, what they may use, and what the models cost.", and has six blocks: the four below, with **By model** after the second and **Model prices** after the third.

1. **Tiles** for the period (this week / this month): run time, tokens, runs, cost. Cost carries the badge **Estimate** whenever any of it comes from a subscription: "Subscriptions have no per-token price; this is what the same tokens would cost at the prices set below."
2. **By project and team**: a row per project with its budget for the period, then its teams in reporting order: run time, tokens, runs, cost, and the team's budget as a bar with its sentence ("81% of 20 h a week · you were told at 80%").
3. **Budgets**: every budget as scope, measure, period, bar and state: *Within budget*, *80% reached*, or *Paused N issues* with **Raise**. "New budget" asks for exactly those four things (GOV-1). Budgets nest: a team's budget fits inside its project's, and a project's inside the organization's; reaching any of them pauses that scope. The block says so in the web client's words: "Budgets nest: a team's fits inside its project's, and a project's inside the organization's. Reaching any of them pauses that scope. People are told at 50% and 80%." With none it reads "No budgets are set. Nothing limits what your teams use." A member who is not an owner or an admin has neither New budget nor Raise and reads "An owner or an admin sets and raises budgets."
4. **Credentials**: each worker login and organization key that paid, with its limit as last seen. A footnote keeps the figures honest: "Limits are what the harness last reported. An account used outside Gremlet moves without Gremlet seeing it."

**By model** is a third table, under By project and team: a row per model with its run time, tokens, runs and cost. A period in which nothing ran shows "Nothing has been used in this period." in place of each table, and usage that belongs to no team, project or model is a row named "Not attributed". Each block loads by itself and says "Loading…", or what it could not load: "Could not load this.", "Could not load the budgets.", "Could not load the prices." (specified here, not drawn).

**Model prices** is the block after Budgets. Gremlet ships with no prices, and a cost is counted only from a price somebody set. A row per model: the model and its provider; input, output and cached input in dollars per million tokens; the day the price counts from. An owner or an admin sets one with five fields (Provider, Model, Input, Output, Cached input (optional)) and **Set price**. Setting a model again starts a new price and keeps the old one for earlier usage. Everyone else reads "An owner or an admin sets prices." With no price set the block says "No prices are set. Money budgets work only after prices are set: usage with no price counts nothing toward them, and no default prices ship with Gremlet.", the Cost tile reads $0.00 without its Estimate badge, the cost columns hold a dash, and the page opens with "69 usage reports have no price, so their cost is not counted. Set the price of their model below." The same line, with its count, shows whenever a model that ran has no price.

**New budget** asks for four things: what it applies to (the organization, a project or a team; a team's budget covers the teams below it), the measure (run time in hours, tokens, runs, or cost in US dollars), the period (a day, a week, a month, or in total) and the limit. A cost budget made while no prices are set says so before it is saved: "A money budget counts only usage that has a price. No prices are set yet, so it would count nothing until they are."

**Thresholds** (GOV-2): at 50% an update, at 80% a notification and an amber bar, at 100% the scope is paused: its running run is stopped with session and workspace saved, the issue shows "Paused by budget", and the people who can raise the budget get a Budget ask. **Raise** is a small dialog: the budget, what is used, what is paused and since when, the new limit, and whether it applies from now on or for this period only. Its button says what it does: "Raise to 60 and resume". It also says who may: "Web team cannot raise its own budget; this needs you or another admin."

Colour is never the only signal on a bar: every bar has its figure and, past a threshold, a status word and icon.

**Usage that is not known yet** (AGT-19). When the usage of a run has not been reported, the page opens with one line: "The usage of 1 run is not known yet. Run 3 on GRM-142 ran on mira-mbp, which has not reported it. Budgets count what has been reported, and the rest is added when it arrives. No start, resume or budget waits for it." The run itself reads "usage unknown" where its tokens would be (6.11).

### 6.8 Settings

Two groups, so that nobody has to wonder whether a switch is theirs or everybody's.

**You**

| Section | Holds |
| - | - |
| Appearance | Mode (system, light, dark); the theme, picked from a gallery (below); gremlin motion; the tab strip on the web. |
| Notifications | Push on this device, with its states; the member's devices; what is pushed, a switch per kind of card; what a push shows (section 8). |
| Secrets | My secrets, then the organization's (below). |
| Tokens | Personal access tokens, connected apps and CLI sign-ins, each with a way to revoke it (section 6.14). |
| API keys (organization, owners and admins) | One key per harness, and for oh-my-pi one per provider that takes a key (Anthropic, Google, OpenAI), each a row of its own with its limit as last seen (AGT-4; section 16, question 23). A run of oh-my-pi uses the key for the provider of its team lead's model, and each oh-my-pi row says so: "atlas runs oh-my-pi on the organization's keys, and on this one when the team lead's model is Anthropic's." A row without a key names its provider ("No Google key") and says what waits for it. **Add key**, **Replace key**, **Remove key** on each row; the provider is fixed by the row and is not typed ("Add a Google key for oh-my-pi"). Removing asks first and says who runs on the key ("Workers that are not signed in to Codex CLI can no longer run its teams.", or for oh-my-pi "oh-my-pi teams whose lead's model is Anthropic's can no longer run on workers that are not signed in."). The oh-my-pi block also names the workers in containers, which run oh-my-pi on these keys only (6.5). The lead sentence: "A worker that is not signed in to a harness uses the organization's key for it. Workers created on demand use only these. oh-my-pi takes a key per provider, and a run uses the one for the provider of its team lead's model." Member accounts, their order, the fallback switch and same-provider routing are gone (D67). |

**Themes** (the owner's decision of 2026-12-01, which replaced the choice of one visual direction). Gremlet has many themes and a person switches between them. Appearance opens with the sentence "How Gremlet looks to you. Nobody else sees your choice."

- **Mode** is the first control: System, Light, Dark. It is apart from the theme because every theme has both.
- **The gallery** is a grid of cards, one per built-in theme. Each card is a small picture of the shell drawn in that theme's own colours, type and corners, in the current mode: a sidebar, a title, two lines of text, a gremlin, the status colours and the primary button. Under it are the theme's name and one sentence. The default theme and the high-contrast theme carry a chip that says so.
- **Choosing a card applies the theme at once**, with no Save: looking at it is the only way to judge it, and choosing another card is the way back. The gallery is a radio group, so the arrow keys move through it and each move applies.
- The command palette has **"Change the theme"**, which opens this page.
- The choice is personal and belongs to the member, not to the device: it is kept on the platform and follows the member to their other devices, together with the mode. One device can differ. Under the gallery a switch, **A different theme on this device**, keeps what is picked here on this device ("Off: every device of yours shows the theme and mode you choose. On: what you pick here stays on this device."). This is a default of PRD v1.5 that the owner has not confirmed (CLI-3, PRD section 13.2, architecture section 12.1). The prototype has no platform behind it and keeps the choice in the browser.
- Members cannot make their own themes in the first release. That is also a default of PRD v1.5 awaiting the owner; the theme format allows it later ([themes.md](themes.md)).

A theme changes colour, type and the shape of corners. The layout, the components, the words and the meaning of every status are the same in all of them, so nothing in this document depends on the theme. The built-in themes, what a theme may set and the contrast each must reach are in [themes.md](themes.md).

**The organization** (admins; members see it read-only)

| Section | Holds |
| - | - |
| Members | People, their roles and what each is responsible for; invite by link ("works once and lasts 7 days"); pending invitations with Revoke (6.13). |
| Team templates | A browser of the organization's templates, single teams and trees: what each hires, where it is hired, Hire, Export, Import (6.4). |
| Hiring policy | What managing teams may hire by themselves: the organization's limits, and the projects and managing teams that narrow them (6.4). |
| Approvals | The gated actions (merge, publish or deploy, send a message outside, delete what cannot be restored, hire a team, spend above a budget), each set to Allowed, Asks first or Never; a team or a project can only be stricter. Two rows are locked with the reason: changing a rule or a skill always asks, "an agent never widens its own powers without a person". |
| Run guards | How often an issue and a team may start runs, how many runs in a row may change nothing before an issue is held, and how failed starts are retried; for the organization, and narrower for a team (6.11). |
| Rules | Organization rules and the list of disciplines. |
| GitHub | The instance's GitHub App and this organization's installations of it (below); another git remote as the fallback that needs no setup. |
| Security | Subscription logins through unofficial clients (Allowed or Forbidden, GOV-11, with what each does to existing accounts); Pause all teams; the address of the Gremlet toolset for other clients (MCP-3). |

Every setting that changes what an agent may do says when it takes effect (now, or from the next run) and writes to the audit trail.

**Secrets.** A secret is a name and a value that runs get as an environment variable. There are four scopes, and each has a block of the same shape: **My secrets** and **Organization secrets** in Settings → Secrets, **Project secrets** in the project's Settings, **Issue secrets** at the foot of the issue's Overview. Each block says in one sentence who gets its values and what overrides them; the narrowest scope that has a name wins: the issue, then the member, then the project, then the organization. A row is the name, when it was updated and when a run last used it ("Never used" otherwise), **Replace** and **Delete**. A value is never shown again. Add and Replace are one dialog: the name (fixed when replacing), the value, and "The value is never shown again. Use a scoped, revocable credential." A name Gremlet keeps for itself is refused under its field ("Use an environment variable name other than PATH, HOME, or a name starting with GREMLET_."), and so is a value outside 1 byte to 64 KiB. Delete asks once and says what follows: "New runs will no longer receive NPM_TOKEN from this scope. A broader secret with the same name may apply instead." Everyone changes their own and an issue's. Owners and admins change the organization's and a project's; others read the names under "Only owners and admins can change these secrets." Where a project's secret has the name of one of the organization's, its row says which one is used.

**GitHub.** "One GitHub App serves the whole instance. Teams clone and push through short-lived tokens the platform mints for each run; no token is stored." The page has two blocks. *The App*: before one exists, an owner or an admin gets a field for the GitHub organization that owns it ("Leave empty for your own account") and **Create the GitHub App**, which goes to GitHub and comes back; everyone else reads "An owner or admin who administers the instance creates its GitHub App." Once it exists the block reads "App gremlet-hq on gremlet": its name, which opens the App on GitHub, and the account that owns it. *Installations*: a row per installation connected to this organization, with whose it is, "all repositories" or "selected repositories", when it was connected, and **Connected** or **Suspended**; **Install on GitHub** for an owner or an admin; with none, "This organization has not connected an installation yet." An instance set up without GitHub says "This instance is not configured for GitHub." in place of the blocks, and one that does not know its own address says "The instance needs its public address (GREMLET_PUBLIC_URL) before GitHub can send the browser back to it." Another git remote stays the fallback that needs no setup.

Coming back from GitHub shows one line above the blocks, in the web client's words:

| When | The line |
| - | - |
| The App was created | "The GitHub App was created. Install it on the repositories your teams work on." |
| An installation was connected | "The installation is connected to this organization." |
| It waits for approval | "The installation was requested. An owner of the GitHub organization approves it on GitHub." |
| The link is old, or not this instance's | "This link was used before, has expired, or was not issued by this instance. Start again from this page." |
| There is no App | "This instance has no GitHub App yet. Create it, then install it." |
| The account cannot see the installation | "Your GitHub account cannot see this installation of the App. Install it again from an account that can." |
| Another organization has it | "Another organization of this instance already connected this installation." |
| A second App was made | "This instance already has a GitHub App. Delete the one GitHub just created." |
| GitHub named no installation | "GitHub did not say which installation it made. Install the App again." |
| GitHub refused a step | "GitHub refused a step of the setup. Start again; the instance's log says why." |
| Anything else | "GitHub setup did not finish. Start again; the instance's log says why." |

A step that cannot start says so in the same place: "The GitHub App could not be started." or "The installation could not be started."

**Effective permissions** (GOV-13, P1; specified here, not drawn). "What may this team do, and who said so?" gets the kind of answer that "what is this agent told, and why?" has in Effective context (6.6), in the same layout. It is a view on a team's settings, where the lead or a subagent is chosen, and on a member's row in Members. It lists every permission that applies, grouped as the PRD groups them: capability groups; tools and connections; repository access; approval gates; the autonomy level; hiring limits. Each line has its value and a chip for its source: the organization's, the project's or the team's policy, the template, the hire, the role, or **Default**. A second list, **Denied**, holds everything refused, each with its reason in one of four fixed phrases: not granted; the responsible member lacks it; asks first; not enforced by this harness (D39). The view is read-only, and a source chip links to where that value is set. Three blocks drawn in this document are parts of it already and use its words: "In force" in the hiring policy, the source chip on every line of "What applies to" in the workspace policy, and Repository access. The view is computed by the rule that decides each call, so the toolset and the API return the same list.

### 6.9 From an empty instance to a working team

The first screen after creating the admin account is the normal shell with an empty sidebar ("No projects yet") and one page: **"Nobody home yet. Five steps from an empty instance to teams that work while you do something else. About ten minutes."**

| Step | What it says | Its button | Done when |
| - | - | - | - |
| 1. Pair a worker | "A worker is a machine that runs your agents. Pair this computer or another one with a code." While it is the next step, under that sentence "On the machine that should run work:", one command block with **Copy** holding `curl -fsSL https://raw.githubusercontent.com/tmwh/gremlet/<this instance's version>/deploy/install.sh | sh -s -- cli` and `gremlet worker pair --server '<this instance's address>'`, then "It prints a code. Confirm it in Workers." and, muted, "On a Mac you can install the desktop app instead: it is a worker too." | Open Workers | A worker is online |
| 2. Sign the worker in to a harness | "Sign the worker in to Claude Code, Codex CLI or oh-my-pi, or add an organization API key in Settings." | Open Workers | The worker has a credential for one harness |
| 3. Add a repository | "Create a project and say where its work lives: a repository, or just a folder for documents." | Open Projects | A project exists |
| 4. Create a team | "Teams are hired into a project: a lead and a roster that run on your worker." | Open Teams | A team exists |
| 5. Assign an issue | "One sentence is enough. A team starts a run on it." | New issue | An issue exists |

These are the web client's steps (17.9). The organization is not one of them: first-run setup made it (6.13), and one muted line above the list says so: "Gremlet HQ is set up." Each step carries one word: **Done**, **Next** or **Later**. A done step is ticked and has no button; the next step's button is filled; the later ones are dimmed and keep an outlined button, so there is one obvious thing to do and nothing is out of reach. While the platform is asked what exists, the list's place reads "Checking what is set up…". A member who is not an owner or an admin sees one sentence and no list: "Owners and admins set this instance up."

Each step can also be done from its normal place and the checklist notices. After step 5 the page says "That is everything. Your team is working. You will hear from it when it needs a decision." and links to the inbox; the checklist then disappears from the sidebar. Below the list, one line for people who prefer to ask: "You can also set all of this up by asking: connect any MCP client to this instance and say what you want."

A person invited to an existing organization skips to a shorter list (drawn here, not in the web client; 17.9): pair their own computer and sign it in, if they want their own subscription to run their work, then "Say hello to a team".

### 6.10 The workspace of a project

(WRK-22 to WRK-27, D61.) A repository can be too large for a checkout per issue on every machine. So how it reaches a worker is a setting of the project with a tab of its own, **Workspace**, and not a detail of setting up a worker. The lead: "How gremlet/gremlet reaches a worker: how many checkouts exist, how much is fetched, and how much disk they may use. A worker or a team can differ where it must." A project with no repository has nothing to set and says so: "Launch has no repository. Its files live in the project's Drive, which every workspace mounts. There is nothing to clone and no checkout to share."

| Block | Holds |
| - | - |
| **Checkouts** | The four modes as four cards, each a title and one sentence, one of them chosen: *A worktree per issue* (marked Default), *A clone per issue, in a container*, *One shared checkout*, *A member's existing checkout*. Under them, who the chosen mode is for and, for the two modes with one checkout, how teams take turns (below) and **Build output between teams**: Keep or Clean ("Kept: the next team builds faster and is told what was left. Cleaned: every team starts from a tree with nothing ignored in it."). Choosing a mode says when it holds: "Applies to workspaces made from now on. Existing ones stay as they are until their issue closes." |
| **The repository** | Its name and size both ways ("41 GB with every file of its history · 6.2 GB fetched this way"). **What is fetched**: *Everything*; *History without old file contents* (the default); *Recent history only*, shown disabled, because it comes later and is never a default. **Paths**: "The whole tree", or named directories; a team template can name paths of its own, and a team gets the project's plus its own. |
| **Limits on each worker** | The most workspaces of the project, with what happens at the limit; the disk budget in GB, with what it counts; what happens when an issue closes (remove its workspace, or keep the last ones warm); copies for teams that only read; and how long to wait for a worker that already has the repository, with how long the last full fetch took. |
| **Where it differs** | The overrides, a row each: a worker or a team, the settings that differ there as chips ("Checkouts: Shared checkout", "Disk budget: 120 GB", "Paths: apps/web, packages/ui, packages/tokens") and who set them. Two buttons add one, *For a worker* and *For a team*. The rule is stated: "The most specific setting wins: a team's over a worker's, a worker's over the project's." |
| **What applies to** a team **on** a worker | Two selects and, under them, the policy resolved for that pair. Every value carries a chip that names where it comes from: the project, the worker or the team. A last line says what it means for that team: it writes in a directory of its own; or it holds the one checkout while its run or a background command lives, and the next writing team waits; or it only reads, uses no checkout at all and gets a read-only copy at the revision it reviews. |
| **On the workers now** | A block per worker that has the project: the block of the worker's page (6.5). |

**Words for what a person gets, not for the git feature.** "History without old file contents: every commit, so log, blame and merges work, and a file's old contents only when something asks for them." "With paths, a workspace holds only those directories, and large files are fetched only inside them." The git terms (blobless, sparse, shallow) are for the CLI and the documentation.

**Taking turns on one checkout** (WRK-26). With one shared checkout, or a member's existing one, one writing team holds the checkout while its run or a background command of its run lives. The issue of the team that is next has the status *Waiting for the checkout* and the sentence "Core team 2 holds the checkout on atlas for GRM-144. Core team is next." with **See the queue**. The queue is a small dialog:

| Line | Example |
| - | - |
| Holds it | Core team 2, for GRM-144, since 13:54. "Its run is live, and cargo watch runs in the background." |
| Next | Core team, for GRM-142, waiting 12 minutes. |
| It lets go | "When its run ends or waits for a person, a timer, CI or another team, and no background command of the run is alive." |
| Then | "Its work is saved, the tree is cleaned, and Core team starts on its own branch with the work it had saved. Build output is kept, and Core team is told what was left." |
| Readers | "Management reads a copy of its own and does not wait." |
| Actions | *Workspace settings* · **Move Core team to another worker** · Close |

Waiting for a turn is ordinary waiting. Nobody is asked and no card is raised, and a message sent meanwhile is kept: "Sent now. Rivet reads it when Core team gets the checkout." A member's existing checkout is never reset over the member's own uncommitted work, and the mode's card says so.

**Parking** (WRK-25). At the limit on workspaces, the waiting issue that was used longest ago is parked: its work is saved, its directory is removed, and it comes back at its next run. The worker's block names it ("Parked at 13:10 to stay under 3 workspaces"; "Parked: branch and saved work, no directory"). Parking asks nobody, never touches a running workspace, and is not mentioned in the issue's conversation, because nothing a person does changes.

**A full disk is a named cause** (WRK-25). When the budget is used up and nothing safe to remove is left, the run is held: status *Held: no disk space*, sentence "atlas has 0.8 GB left of the 120 GB Gremlet may use there.", action **Free space**. On the Workspace tab and on the worker's page the figure turns red with its number, and a callout names the held issue and the largest part that can go. **What holds the space on atlas** lists the parts with their sizes. Each has either **Remove**, with what removing costs ("Build output kept for the next team · 24.8 GB · The next build on atlas starts cold."), or the reason it stays ("The shared checkout · 38.5 GB · In use by Core team 2."). It says what will never be done: "A running workspace is never removed to make room." The other way out is in its footer, *Raise the disk budget*. Once enough is freed the held run starts, and the toast says so.

**Readers** (WRK-27). A team with read access gets a read-only copy at the revision it reads, and shares it with other readers of that revision. The worker's block names the copy ("Management reads 9c41e7a, the head of gremlet#31, in a copy of its own. 1 of 2 reader copies."). Past the limit on copies a reading run waits for one, and says so like any other wait.

**A worker without the repository** (WRK-25). Placement prefers a worker that already has it. When none is free after the set wait, another is used, and the issue says how long the fetch will take, from the last one measured. The setting and the last measurement are on the Workspace tab; the sentence on the issue is specified and not drawn.

### 6.11 When work cannot run

(ISS-15, TEAM-21, RUN-16, RUN-17, AGT-19, D63.) Principle 3 says that a status names its cause. These requirements make the same promise for work that has not started, for work that waits on other work, and for work the platform has lost track of. One rule covers them: **one cause, one sentence, one action**, and the same sentence wherever the cause shows.

**The statement** (ISS-15). When an issue is given to a team that cannot start it, the interface says so at once and keeps saying it until the cause clears. It has two forms.

| The cause | Reads | Carries |
| - | - | - |
| Needs a person: the team or its project is paused or held; a budget it counts against is used up; no worker can take its runs (none in its pool offers its harness, the one it is pinned to is offline, or it has neither a login for the harness nor the organization's key; for an oh-my-pi team on a worker in containers with no organization key the cause reads "oh-my-pi needs an organization key in a container"; when a model of an oh-my-pi team is of another provider than the worker's chosen login and no key serves it, "A model’s provider is not the worker’s oh-my-pi login"; when the lead's model needs a provider's key that the organization lacks, "The lead model’s provider needs an organization key") | "**Nothing will run on GRM-143 until this is cleared.** Core team used its 20 hours of run time for this week." Amber, with the alert icon. | For a person who may take it, the one action that clears it: Resume Core team, Raise the limit, Sign in, Add the key, Change provider, Move Core team. For everyone else, no button and a name: "Tomás, who manages atlas's logins, can clear it, and has been told." |
| Clears with time: every credential the team could use is in a limit window with a known reset; the checkout is held by another team | "**GRM-143 cannot start yet.** atlas's Claude Max, the only credential Core team can use for oh-my-pi, is limited until 16:40. It starts by itself when the limit resets at 16:40. Nothing is needed from you." Neutral, with the clock icon. | Nothing. |

When the team is only busy with other issues there is no statement, and the issue gives its place in the queue as before ("2nd in Core team's queue").

The statement appears in three places with the same words: in **New issue** as soon as a team is chosen (6.2; "Management is free." still follows it), at the top of the conversation of an issue that has not started, and in that issue's status line (*Cannot start* with the action, or *Waiting*). The API's answer and the toolset's result to a team that delegated carry the same reason, and the delegating team's step shows it in its work block; that step is specified and not drawn.

**Nothing to route it to** (US-12.10). An issue that routing could not place carries a statement of the same form, at the top of its conversation and in its status line, whose word is *Not assigned*: "**GRM-147 will not start.** No routing rule of Gremlet matches it, and Gremlet has no intake team." Its one action is **Assign**, which opens the team picker, and under it, muted: "An owner or admin can give Gremlet an intake team, so the next issue like it finds one." (the words are a link to the project's Intake settings for an owner or admin). Assigning is the action and setting the intake is not, because routing runs when an issue is created ready, leaves the backlog or changes project, never when the intake changes; setting it is offered for the next issue. A project with neither routing rules nor an intake team routes nothing and says nothing. In **New issue**, with *Intake decides* chosen in a project that has rules and no intake team, the line under the field reads "If no rule matches, nothing starts until someone assigns it. Gremlet has no intake team." In lists the team cell reads "Not assigned" with the warning icon and the title "Nothing will start". The statement goes when the issue has a team, which answers with its own cannot-run statement. The build shows the platform's sentence as text and no action (17.19, row 219).

**Stuck below** (TEAM-21). An issue that waits on another issue shows that issue's cause as its own. Its status line already names what it waits on, and now says how that stands: "Waiting on GRM-142 (cannot run) and GRM-143 (queued)". When the cause needs a person, the waiting issue also carries a card, **Stuck below**, with the subtitle "the cause is not on this issue":

| Line | Example |
| - | - |
| Title | GRM-120 waits on GRM-142, which cannot run |
| Cause | Core team used its 20 hours of run time for this week. |
| Comes from | GRM-142 → GRM-120, the chain as links |
| Also waits | GRM-143, queued for Core team |
| Who can clear it | Mira, who is responsible for Core team, or an admin |
| Buttons | *Open GRM-142* · the action that clears the cause (**Raise the limit**) |

The cause passes up through every issue that waits in turn, so three levels up the card is the same with a longer chain. The responsible member of each waiting issue gets one card in the inbox, **Cannot run**, for one cause, however many of their issues wait on it; it lists them ("GRM-142 and GRM-143, and GRM-120 above them"). The cards go when the cause clears, whoever cleared it. When the cause clears with time there is no card anywhere, and the waiting issue has a notice: "GRM-120 waits on GRM-142, and Mira's Claude Max, the only account Core team can use for oh-my-pi, is limited until 16:40. It clears by itself at 16:40, so nobody is asked."

**Guards on wakes and retries** (RUN-16). Two of the guards are visible.

- *Holding triggers.* An issue that started as many runs as it may in an hour keeps further triggers and gets them together when the hour allows. Status *Holding triggers*: "12 runs started here in the last hour. 3 CI results are kept until 14:31." Nobody is asked. The notice ends with the exception, and the composer's hint repeats it: "Starts a run now. A person's message is never held by the cap."
- *Held: no progress.* After five runs in a row that changed nothing the issue is held, and its responsible member gets one card. It lists the runs (number, trigger, time, length, "nothing changed"), what started them ("CI results on gremlet#31, where one check fails and passes in turn"), what they spent, and what the hold stops ("Only this issue. Core team took GRM-143."). It defines its term once: "'Nothing changed' means no status change, no comment, no change in the workspace, no deliverable, and no issue, ask or approval created. A run's one-line note and a renewed timer do not count." Buttons: **Resume**, *Resume, hold after 10*, and *Stop the issue*. The issue is drawn as paused with the words "Held: no progress", in lists as well.

Retries with backoff need no new screen. The Failed state already names the attempts, and a run between two attempts says when the next one is.

The values are in Settings → **Run guards**, each a number with a sentence: runs one issue may start in an hour (12); runs one team may start in an hour (60); runs in a row that change nothing before an issue is held (5); the first retry after a failed start or a passing harness error (30 s, then twice as long each time, up to 30 min); attempts before the run ends as failed (5). **Narrower for a team** lists the teams that have their own values, as chips, with who set them and why. A last block, "Always there, not a setting", states what cannot be turned off: a person can end any run, and late usage never blocks.

**Ending a run without its worker** (RUN-17). A run that stays too long in a state that should be brief (starting, ending, or running while its worker has been unreachable past the grace period) is marked **Needs recovery**: on the issue, in issue lists, and as one card in the inbox of whoever may stop it. The card names the state and since when ("Ending since 14:07. It should take seconds."), the worker ("mira-mbp has not answered since 14:07") and what the run holds ("Core team, so GRM-143 cannot start"). It has one button, **End the run now**. The same action is in the palette for any run that has not ended: "End the run now · Without waiting for its worker".

The action is an alert dialog, because it gives up work: "End run 3 now? This does not wait for mira-mbp and does not ask it anything. Use it when a run is stuck and its worker does not answer."

| Line | Says |
| - | - |
| At once | Run 3 is marked lost. Core team and GRM-142 are free, and GRM-143 can start. |
| The old run | Fenced. Nothing it sends from now on is accepted, so it cannot write to this issue or to gremlet#31 afterwards. |
| Its work | Everything up to the checkpoint of 14:03 is kept. What it did after that stays on mira-mbp and is offered to you as a separate checkpoint when the worker returns. |
| Usage | Shown as unknown until mira-mbp reports it, then counted. Nothing waits for the report. |
| Record | Written on the issue and in the audit log, with your name. |

Its buttons are *Keep waiting* and **End run 3**. A last line says when not to use it: "Anyone who may stop this run may end it. A run on a worker that answers is stopped the usual way, with its session saved."

Afterwards the status line reads *Ended by you*, the issue's status is "Run ended" until its next run, and the composer starts that run from the last checkpoint. When the worker returns, the issue gets a card, "mira-mbp is back", titled "Run 3 left work that was never saved": the files with their sizes, where the work is kept ("A checkpoint of its own, beside the workspace. It is not applied unless you say so."), the usage that arrived late, and **Apply to the workspace**, *Look at it* and *Discard*. A hold has the matching action, releasing it, on its own card: Resume on a no-progress hold, Resume on a stopped run or a paused team.

**Usage that is not known yet** (AGT-19). A run whose usage has not been reported reads "usage unknown" where its tokens would be: on the run's divider in the conversation and in the Runs list of the Overview. Usage and budgets says how many runs are in that state (6.7). A late report is added without a notification; the card of the returned worker mentions it ("Reported late: 4m 31s and 44k tokens. It is counted in Core team's budget now."). Nothing waits for a report: raising a limit or releasing a hold resumes work at once.

**Who sees what** follows one split. A cause that needs a person raises a card for the people who can clear it and, for everyone else, a statement with their name and no button. A cause that clears with time raises nothing and is only stated. Colour follows the split: amber and the alert icon for the first, neutral and the clock for the second. Red stays with failure and with *Needs recovery*.

### 6.12 The Drive

(DRV-1, WEB-3.) A Drive holds files outside git and keeps every version of them. There is one for the organization, one for each project, one for each team and one for each member. People keep notes, plans and reports there; a team reads the Drives of its run, and its lead writes its own team's Drive and its project's. The Drive has an entry of its own in the sidebar's first group, under Organization. On a phone it is the first row of More. The palette goes to it and finds a file by its path.

One screen has three parts: which Drive, a folder, a file. On a desktop the Drives are a column beside the folder, as the sections of Settings are, and a file takes the folder's place with the path above it leading back. On a phone each part is its own screen. The address names the Drive, the folder and the file, so a comment can link any of them: `/drive/organization/…`, `/drive/project/<id>/…`, `/drive/team/<id>/…`, `/drive/member/…`. A folder's address ends with a slash. A member's Drive carries no id, because nobody else can open it.

**Which Drive.** The organization's first, then each project the person sees with its teams under it, then **Mine**. A project or team the person cannot see is not listed, and another member's Drive never is. A Drive nothing was written to is listed like the others; the platform makes it on its first write.

**What a Drive is** stands above its files in two lines that never fold away: who reads and writes it, and where a team finds it in its workspace.

| Drive | Who reads and writes | In a workspace |
| - | - | - |
| Organization | "Everyone in Gremlet HQ reads it. Owners and admins write." A member who is neither reads: "…so you read here and change nothing." | "Every team sees it at drive/organization/ and cannot change it." |
| Project | "Everyone who sees Gremlet reads and writes it. So do the leads of its teams." | "Gremlet's teams see it at drive/project/." |
| Team | "Everyone who sees Core team reads and writes it. So does Rivet, its lead." | "Core team sees it at drive/team/." |
| Mine | "Only you read and write it; owners and admins do not. **A team working on an issue you are responsible for can read it**, and what it reads can show in the run's transcript to everyone who sees that issue." | "Such a team sees it at drive/member/ and cannot change it." |

The line on a member's Drive is a disclosure, so it is set apart from the others and is there on every visit: an owner cannot open this Drive, but what a team read from it can appear in a transcript that others read.

**A folder.** The platform has no folders. A folder is the beginning of a path, and the client makes folders from the paths it lists. Above the rows: where this is, as links back up; **New file**; **Upload**; and **Show deleted**. The rows are folders first, each with the number of files under it, then files by name. A file's row has its name, who wrote the current version (a person, or the agent with its team, the run and the issue), when, its size and "v5". With Show deleted, a deleted file is struck through, says "Deleted Mon 12:00. Its 3 versions are kept." and opens its history. A member on the organization's Drive has no New file and no Upload.

**Kept by Gremlet.** The names `rules/`, `skills/` and `memory/` are taken at the top level of every Drive: the platform keeps the owner's rules, skills and memory under them, not as files a person writes, and refuses every write, delete and restore there. They are shown as what they are: a block of its own after the files, "Kept by Gremlet, not as files", with three locked rows that say what each holds and open the Context of that owner (a team's Context tab, a project's, Settings → Rules for the organization). On Mine the rows are names only. Typing one of these names as the start of a path says so under the field before anything is sent.

| State of a Drive or a folder | Says |
| - | - |
| Nothing written yet | "Nothing in Gremlet's Drive yet. A file written here keeps every version, and Gremlet's teams can read it." with **New file** for whoever may write. The block of kept names follows it |
| Loading; failed | Skeleton rows; "The Drive could not be loaded. Nothing in it changed." with **Try again** |
| More than 1,000 files | "The first 1,000 files are listed. Open a folder to see the rest of it." A folder lists by its own path, so it has its own 1,000 |
| A folder with nothing under it | "Nothing at reports/2025/" with the way back |
| The Drive is full | The card below, above the path |
| Offline | The banner of 4.6; New file and Upload are off, "Not while you are offline." |

**A file.** Its name; under it "Version 5 · 2.1 KB · Rivet of Core team wrote it in run 3 on GRM-142, Mon 17:43", the run a link to the issue. Then **Edit** (a text file, for whoever may write), **History**, **Download**, and a menu with **Replace with a file** and **Delete**. On a phone the name is the screen's title and the actions are a bar at the bottom: Edit, History, and the menu.

| The file is | Shown as |
| - | - |
| Markdown | A switch, **Document · Source**. Document renders it by the rules of the document view in 6.1: Markdown only, no HTML from the text, a picture as a frame with its name |
| Other text | The text as written, in the fixed-width face, lines wrapped |
| Text over 1 MB | "Larger than 1 MB, so it is not shown here. A team cannot read it with drive_read either: it reads it from its workspace." with **Download** |
| Not text | "Not a text file. image/png, 184 KB. Download it to open it." Pictures and PDFs shown in place come later (DRV-3) |
| An earlier version | A bar above the text: "Version 2 of 5, written by Mira Kovač on Fri 16:10." with **Restore as version 6** and **Back to the current version**. Edit is off |
| Changed while it is open | A bar: "Rivet of Core team wrote version 6 just now, in run 4 on GRM-142. This is still version 5." with **Show version 6**. The text on the screen never changes under the reader |
| Deleted | "Deleted Mon 12:00. Its 3 versions are kept; restore one to bring the file back." with **History** |
| Loading; failed; no such file | A skeleton; "The file could not be loaded." with **Try again**; "No file at reports/plam.md. Nothing in Gremlet's Drive has this path." with the way to the folder |

**Delete** applies at once and says "Deleted. Its 5 versions are kept." with **Undo**, which restores the last version as a new one. Teams stop seeing the file from their next run.

**Writing.** **Edit** turns the text into a field in place, with **Save as version 6** and **Cancel**, and the line "You are editing version 5. It is kept when you save." **New file** is the same field with a path above it, filled with the folder; **Upload** and **Replace with a file** take one file from the device. On a phone the editor is the whole screen with Save in its header. Every save names the version it started from, so it can never silently cover a version the person has not seen.

| State | Says |
| - | - |
| Saving; saved | "Saving…"; the file at its new version and "Saved as version 6." |
| Leaving with unsaved text | Asks once: "Leave without saving? Your text is not kept." |
| Someone wrote meanwhile | Above the field, which keeps the text: "Rivet of Core team wrote version 6 in run 4 while you were editing, at 14:31. Your text is not saved yet." with **See version 6** and **Save mine as version 7**. Both versions are kept either way. The same bar appears as soon as the newer version arrives, without waiting for the save |
| The file was deleted meanwhile | "reports/plan.md was deleted while you were editing. Your text is not saved yet. Saving brings the file back with its history." |
| A path that is not allowed | Under the path: "A path has 1 to 32 parts separated by /, no part named . or .., and no backslash." |
| A kept name | Under the path: "rules/ is kept by Gremlet. Change a rule under Context." Save is off |
| New file on a path that exists | "reports/plan.md is already here. Open it to edit it." |
| New file on the path of a deleted file | Saved as its next version: "Saved as version 4. reports/old-plan.md had been deleted; its earlier versions are in History." |
| Too large; empty | "A file holds up to 10 MB. This one is 14 MB."; "An empty file cannot be saved." Both before anything is sent |
| The Drive is full | "Not saved: the Drive is full. Your text is still here." and the rest of the card below |
| No longer allowed | "Only owners and admins change Gremlet HQ's Drive. Your text is not saved. Copy it if you need it." |

**History** lists the versions newest first, 50 at a time with **Show older versions**. On a desktop it is a column beside the file; on a phone its own screen. A row has "Version 5", **Current** on the newest, who wrote it and when, its size, and what it came from: "Restored from version 2". Every row but the current has **View** and **Restore**. Restoring makes a new version with that content, "Restored as version 6.", so nothing is rewritten and a restore is undone by restoring another. It also brings a deleted file back. People restore; a team does not. A person who cannot write the Drive reads every version and has no Restore.

**A version that replaced a newer one.** A run works on the files as they were when its workspace was prepared, and what it changed is written back when it ends. If a person wrote the file meanwhile, the run's file still becomes the current version, and the person's version is kept under it. That is never silent. It shows in three places, with one sentence: "**Version 5 replaced version 4.** Run 3 started from version 3; Mira Kovač wrote version 4 at 14:02 while it was going, and the run's file took its place when the run ended. Version 4 is kept." with **See version 4** and **Restore version 4**: on that version's row in History, in a bar on the file while that version is current, and as a mark on the file's row in its folder. The run's summary on the issue names the file too.

**"Drive is full."** The quota is the operator's: one figure for all the Drives of an organization, counted over every version they keep. Nobody in the organization can raise it from the interface, and deleting does not help, so the card says both: "**Drive is full.** A write to Gremlet HQ's Drives was refused at 14:02. Nothing more fits until the operator of this instance raises the quota. Deleting a file frees nothing, because its versions stay restorable." It stands above the path of every Drive and above the field of a write that was refused, which keeps its text. New file, Upload and Edit stay, because a small file may still fit. On the issue, a run whose files could not be written back ends with the same card, naming the files and saying they are still in the workspace (DRV-1).

A restore stores nothing new, so it is meant to work on a full Drive, and the platform is being changed to stop counting it against the quota. Until it is, two states are the fallback. A restore is refused: "Version 2 could not be restored: the Drive is full." And while the Drive is known to be full, Delete asks first, because its Undo is a restore: "Delete reports/plan.md? The Drive is full, so the file cannot be brought back until the operator of this instance raises the quota." Both go when the platform's change lands.

**Sizes** are counted in units of 1024 and written B, KB and MB. Where the platform's own sentence is quoted, it says MiB.

**Live.** What others write arrives while the screen is open. A row in a folder changes in place. An open file and an open field never change under the person: they get the bars above.

### 6.13 People and access

How a person gets in, who the members are, and who sees a private project or team (IAM-1, IAM-2, IAM-4, INS-2). Sign in, first-run setup, the invitation page and Members are drawn from the web client as it is built, word for word; 17.8 lists what the drawing adds. Access to a private project or team is drawn ahead of the web client, on operations the platform has.

**The rules.** There are three roles: owner, admin, member. Owners and admins invite people and change roles; only an owner makes an owner or changes an owner's role; nobody changes their own; the organization's last owner keeps the role. A person is deactivated and reactivated by an owner, or by an admin unless the person is an owner; never the last owner, and nobody themselves. An invitation is a link with a role. It works once and lasts seven days, and nothing is sent: the person who made it gives it to the person it is for. A project or a team is seen by everyone in the organization, or it is private. Owners and admins see every private one by their role; another member sees it only when given access. A team is never seen more widely than its project, and an issue is seen by whoever sees its project and, when it is given to a private team, that team.

**Outside the shell.** Sign in, first-run setup and the invitation share one layout: one card in the middle of the page, at most 400 px wide, the gremlin and the name above it and the instance's address below. On a phone the card is the page. An error is one sentence above the button, and the fields keep what was typed.

| Page | Holds | States |
| - | - | - |
| **Sign in** | Email, Password, **Sign in** | "Checking your session"; "The email or password is incorrect."; "Too many attempts. Wait before trying again."; "Could not reach the instance" with **Try again**; in the desktop app, "Browser sign-in is not available inside the desktop app." |
| **Set up Gremlet** | "Use the one-time code from the server log to create the first administrator and organization." Setup code. *Organization*: name, slug, issue key prefix. *Administrator*: full name, email, password. **Create workspace** | a field refused, marked with its rule in red and "Check the fields and try again."; the code refused, "The request was rejected. For first-run setup, check the current setup code in the server log."; "This instance has already been set up." with a link to sign in |
| **Join {organization}** | "{Inviter} invited you to join as a member." and until when the link works. Email, Name ("For a new account. An existing account keeps its name."), Password ("At least 10 characters. If this email already has an account here, its password."), **Join** | a link for anyone (the email is typed); a link for one address (the email is filled and cannot be changed); "This email already has an account here. Enter that account's password to join with it."; "This invitation is for another email address."; "This invitation link no longer works" with "A link works once and lasts seven days. Ask whoever invited you for a new one."; "You are already a member of this organization. Sign in instead."; in the desktop app, "Open the invitation link in a browser to accept it." |

The slug and the key prefix of setup fill themselves from the organization's name until the person edits them. Joining lands in the inbox; setup lands on the checklist (6.9).

**Members** (Settings → Members) is one page of four blocks for owners and admins, and one for a member.

1. *The people.* A row per person: the avatar, the name with **You** on one's own row, the teams the person is responsible for, and the role. Owners and admins also read the person's email, before the teams; a member's list has no email. The role is a select where the reader may change it and plain text where they may not, with the reason as its title: "Nobody changes their own role", "Only an owner changes an owner's role". A change applies at once and a toast says it ("Tomás is an admin now."); the way back is the same select. A member sees the list and nothing else. Owners and admins have **Revoke tokens and connected apps** on every other person's row, and only an owner has it on an owner's (IAM-7). It asks once: "Revoke the tokens and connected apps of Wen Liu? Every personal access token, connected app and CLI sign-in of Wen Liu in Gremlet HQ is refused at its next request. It does not sign Wen Liu out of a browser, and the role and the work stay." The button is **Revoke**. It is not a way to end a person's access: their browser sessions go on. Beside it, by the same rule, stand **Make a reset-password link** and **Deactivate…**: on every other person's row, and on an owner's only for an owner. On a phone the three stand under one another, each 44 px high.
2. *Invite by link* (owners and admins). Role (Member, Admin, and for an owner Owner), Email (optional), **Make a link**. "The link works once and lasts 7 days. With an email, only that address can accept it. Nothing is sent: give the person the link." The link appears under the form with **Copy** and "Shown only now. If it is lost, revoke the invitation and make another.", because the platform keeps only a hash of it.
3. *Pending invitations* (owners and admins; absent when there are none). Per invitation: the role and the email, or "anyone with the link"; who made it and until when it works; **Revoke**.

Between the people and Invite by link, owners and admins have the fourth block, *Deactivated*, absent when nobody is: "They cannot sign in to Gremlet HQ or act in it. Nothing of theirs is deleted." Per person, dimmed: the name, the email, the role and since when ("noor@example.org · Member · deactivated 28 Nov"); **Left to hand over: 1** while something is, which opens the list below; and **Reactivate**. A member's list shows nobody who is deactivated.

**Deactivating a person** takes them out of the organization and deletes nothing. The sentences use the person's name and no pronoun. **Deactivate…** asks: "Deactivate Tomás Herrera? Tomás Herrera can no longer sign in to Gremlet HQ or act in it, from the next request. The personal access tokens, connected apps and CLI sign-ins of Tomás Herrera are revoked, and reactivating does not bring them back. Nothing is deleted." Under it stands **What Tomás Herrera is responsible for**, read when the dialog opens: a line for each kind that is not empty, with what it is and a link to where it is handed over.

- The teams the person is responsible for, and the teams that report to them: Team settings.
- The open issues the person is responsible for, and the ones assigned to them: the issue list, filtered.
- A run that is going: its issue.
- A personal worker: the worker.
- A hiring policy that names the person as approver: Hiring policy.

Then: "Deactivating hands none of it over. A run that is going finishes. An issue Tomás Herrera is responsible for is then held, and says why, until someone else is responsible for it. You get this list again afterwards." With nothing to list: "Nothing: no team, no open issue, no run, no worker and no approvals." While it is read: "Reading what Tomás Herrera is responsible for…" When it cannot be read: "Could not read it. You get the list after deactivating.", and the button stays. The button names the person, **Deactivate Tomás Herrera**. A refusal stays in the dialog: "Could not deactivate Tomás Herrera. Try again.", and for the organization's last owner "Gremlet HQ would be left without an owner. Make someone else an owner first."

Afterwards the dialog reads "Tomás Herrera is deactivated": "Tomás Herrera can no longer use Gremlet HQ, and the tokens, connected apps and CLI sign-ins of Tomás Herrera are revoked.", then **Left to hand over**, the same lines from the platform's answer, and **Done**. The person is under Deactivated from then on, and the list stays behind **Left to hand over** on that row until it is empty. Nobody who is deactivated is offered where a member is chosen: as responsible member, assignee, the one a team reports to, a worker's owner or an approver. A page that was open before answers "Tomás Herrera is deactivated. Choose someone else."

**Reactivate** asks once: "Reactivate Noor Haddad? Noor Haddad can sign in to Gremlet HQ again, as a member. The tokens, connected apps and CLI sign-ins that were revoked stay revoked: Noor Haddad signs in again and makes new ones. The issues that are held because Noor Haddad was deactivated start again where Noor Haddad is still the responsible member. An issue that was given to someone else stays as it is." A toast confirms: "Noor Haddad can sign in again."

*On the issue.* An issue whose responsible member is deactivated is held. A run that is in an attempt at that moment finishes first, and the conversation says so: "Tomás Herrera is responsible for this issue and was deactivated at 14:06. Run 3 finishes. After it nothing runs on the issue until it has another responsible member." Once held, its status is "Held: no responsible member", the conversation says who and since when (the table of states in 6.1), and under Responsible in the Overview the name stands with **Deactivated** beside it.

**A reset-password link** is how someone who cannot sign in gets a new password, because the instance sends no mail. **Make a reset-password link** asks: "Make a reset-password link for Wen Liu? Whoever opens the link sets a new password for the account of Wen Liu. It works once and for one hour. Nothing is sent: you give Wen Liu the link. Making another ends the one before." **Make a link** turns the dialog to "Reset-password link for Wen Liu": the link with **Copy**, and "Shown only now. It works once, until 15:12. Give it to Wen Liu yourself, over a channel you trust: whoever opens it sets the password. If it is lost, make another; that ends this one." The link is in that dialog and nowhere else; opening the dialog again asks again. The platform refuses a link for a person who is also active in an organization the reader does not manage, and the dialog says so and names nothing: "A link cannot be made here. Wen Liu also belongs to another organization on this instance, and you are not an owner or admin of it. The password is the account's, in every organization." Make a link is off then. Any other failure: "Could not make the link. Try again."

**Set a new password** is the page the link opens: one card, as for sign in. "Set a new password. The link works once. Afterwards you sign in with the new password." One field, New password, with "At least 10 characters.", and **Set password**. A link that is unknown, used or run out gets one page, because the platform answers the three alike: "This link does not work. It was used already, ran out after its hour, or is not a link Gremlet made. Ask an owner or admin of your organization for a new one.", with Sign in. Afterwards: "Your password is changed. Sign in with the new one. The link is used up." The page names no account and no email. Too short: "Use at least 10 characters." under the field. Too many tries: "Too many attempts. Wait before trying again." Anything else: "Could not set the password. Try again." (17.18.)

**Who can see it** is a block in a project's Settings and in a team's Settings, the same in both.

- Two radio rows. On a project: **Everyone in {organization}** ("Every member, and anyone who joins later.") and **Only people given access** ("Owners and admins, and the members listed here."). On a team the first is **Everyone who sees {project}**.
- When it is private, **Who has access**: the owners and admins first, each with "sees every private project and team" and no control; then the members given access, each with who gave it and when and **Remove access**; then **Give access**, a dialog that lists the members without it, to tick.
- Under the list, what follows from it. On a project: "Its teams and issues are seen by the same people, and a private team in it by fewer." On a team: "An issue given to this team is seen only by people who see the team."
- A member reads the block with no control, under "Owners and admins choose who sees this."

*A team in a private project* says so above its choice: "Gremlet is private, so only the 4 people who see it can see this team." A member given a team but not its project has a marked row, "Has access to this team, but not to Gremlet, so does not see it yet.", with **Give access to Gremlet**: the platform keeps such access and counts it for nothing.

*Making one private asks first*, because people lose sight of work in the middle of it. "Make Gremlet private? 3 members stop seeing it, its teams and its issues from their next request: Wen Liu, Ilse Brandt and Kofi Mensah. Owners and admins keep seeing it." Under it the same people as a list to tick, **Give access to**, so that the choice and the first access are one step; the button counts them ("Make private and give access to 1"). A member who is responsible for a team in it is ticked from the start, with the reason: without access they stop seeing the team they answer for. Opening it again asks nothing and says so in a toast; the list is kept, and the block says "2 people keep their access for when it is private again."

*Until access can be given to one member*, a private project or team is seen by owners and admins and by nobody else, and the question is shorter: "Make Web team private? 3 members stop seeing it and the issues given to it from their next request: Wen Liu, Ilse Brandt and Kofi Mensah. Owners and admins keep seeing it. Access cannot be given to one member yet, so nobody else will see it." It has no list to tick, and its button is **Make private**. The people it names are the organization's members whose role is member. When one of them is responsible for the team it warns: "Wen Liu is responsible for Web team. She stops seeing the team she answers for. Choose another responsible member first, or leave it open." It is asked when the choice is saved, whatever control makes it, and only when somebody would stop seeing the team. A team in a private project is seen by owners and admins already; there the open choice is not offered, and a line says why: "Gremlet is private, so only owners and admins see this team." (17.17, row 190.)

*Marks.* **Private** with a lock, as a word: on the project's and the team's header and in the block. A lock with the word for screen readers: on the project's row in the sidebar and on its heading in Organization. The Add a project dialog has "Who can see it" in its first step, set to everyone (the owner's decision of 2026-12-01).

*Something the reader cannot see.* A link to a private project, team or issue shows one page: "Nothing here that you can see. It does not exist, or it is private and you have not been given access. An owner or an admin can give it." It never says which, because the platform answers both the same way.

**Sign out** is in the organization's menu at the top of the sidebar and the last row of More on a phone. It ends the session on this device and shows Sign in.

### 6.14 Tokens, connected apps and signing in a device

Three screens let a person use Gremlet as themselves from outside the app: a page that asks before an app is connected, a page that signs the CLI in with a code, and a settings page that lists and revokes what was made and allowed (MCP-3, CMD-4, IAM-7). All three say one rule: whatever is connected acts as the person and can never do more than the person can. Personal access tokens are built, and so is the CLI's sign-in, on a change that had not landed when this was written. Connecting an app is built too, on a change that had not landed when this was written (sections 17.12, 17.15 and 17.16).

**Connecting an app** (`/oauth/consent`). An MCP client that signs in through the browser sends the person here. The page stands outside the shell, on the card of sign in; someone who is not signed in signs in first and comes back. Anyone can register an app under any name, with any https address to send people back to, and a name can look like Gremlet's own. So the page leads with the host the person will be sent to, only ever quotes the name the app gave itself, and marks an app that registered itself as not verified, whatever it is called. Its title is "Connect an app to Gremlet?", and under it "It asks to use Gremlet's tools as you." Neither carries the app's name. Then, in this order:

1. *Where the answer goes.* "After you answer, you are sent to", and on a line of its own the host of the address the person is sent back to: "quill.example.com". It is the largest and heaviest line on the page, larger than the title, and in the monospaced face, so that letters that look alike differ. The host is in full, never shortened, and as the platform gives it: an international name stays in its ASCII form. For a program on the same machine the line is "127.0.0.1:33418", with "A program on this computer." under it.
2. *Who asks.* The name is quoted and never stands alone: "It calls itself “Quill”." An app that publishes itself at an address has under it "Published at quill.example.com.", with no mark of success, and when that is not the host above, "It sends you to another host than the one it is published at." An app that registered itself has a warning in this place, whatever its name: "Not verified. It calls itself “Gremlet Desktop”. The app chose that name itself, and nothing proves who made it, whatever it is called. Allow it only if you started this yourself, just now, and gremlet-desktop.example.net is where you expect to go."
3. *Where.* "In Gremlet HQ, where you are an owner." Someone in several organizations chooses one, as on the device page below: the list is the session's, the page starts in the organization it is in, and choosing another reads the request again there, with "The app will work in the one you choose and in no other. What it may do is listed for that one." under the list, "Checking the request in Side Yard…" while it reads, and "Could not check the request in Side Yard, so this is still for Gremlet HQ. Choose it again to try once more." when the read fails.
4. *What it may do.* The scopes the app asked for, each a checkbox with the platform's name for it ("issues", "usage.read") and the platform's sentence. Above them: "What the app asked for. Only what is ticked is granted." Only read and issues are ticked from the start, when the app asked for them. Every other scope waits for the person's tick, even when the role holds it: an app that names no scope asks for every one, and ticks by role would hand an owner's or admin's scopes to any request they allow. An elevated scope, one that changes what teams may do or where they run, also says "Elevated: only for an app you would trust with this." With one ticked, a warning under the list names what was ticked: "The app will hold these elevated scopes, which change what teams may do or where they run: teams.manage. It can use them as you." A scope the person's role lacks is listed, cannot be ticked, and says "Your role does not allow this." With nothing ticked: "Tick at least one." When the role allows none of them: "Your role in Gremlet HQ allows nothing of what the app asks for."
5. *What it means.* "The app will act as you in Gremlet HQ, within the scopes you choose. It reaches Gremlet's tools for MCP clients and nothing else. It cannot sign in as you, make tokens or change your password. It keeps this until you revoke it in Settings → Tokens, and asks you to sign in again after 90 days."
6. **Deny** and **Allow**, and under them "Either answer sends you to quill.example.com. To go nowhere, close this page." Either sends the person there: "Sending you to quill.example.com…", with "You allowed it." or "You denied it. Nothing was allowed."

Its other states: "Checking the request"; "This request is no longer valid. Go back to the app and start again.", which an open page turns to by itself when the request stops waiting; "Could not allow it. Try again." If the platform answers that the request was shown for another organization, nothing was allowed: the page reads the request again for the organization that is chosen.

*An app that cannot be trusted* gets one of two pages in the place of the card, at `/oauth/consent?error=unknown_client` and `?error=redirect_mismatch`. Neither sends the person anywhere or has a link or a button to the app. Neither shows the app's name, or the description the address carries, because anyone can write that address. The first is the one message for every app the platform could not find or could not read: "Gremlet does not know this app. Nothing was allowed, and you are not sent back to it. The app is not registered here, or Gremlet could not read what it publishes about itself. Start again from the app. If this page comes back, the app's maker has to fix it." The second: "This app asked to send you somewhere it did not register. Nothing was allowed, and you are not sent there. An app may send people back only to an address it registered. If you did not start this yourself, someone may be using the app's name: close this page.", and "It asked to send you to signin.quill-apps.example.net." when the address names a host, as text and never as a link. Any other error shows the first page.

**Signing in the CLI** (`/device`). The CLI prints a short code and a link, and the person never types a password into a terminal (CMD-4). Anyone can start a sign-in and send someone a link with its code filled in. So the page says where the sign-in came from before anything else, grants only what the person ticks, and signs the CLI in to the organization it shows and to no other.

1. *The code.* "Sign in the Gremlet CLI. Type the code your terminal shows." One field, **Code from your terminal**, and Continue. The link the CLI prints carries the code, so this step is skipped. A wrong code: "No sign-in is waiting with this code. Check it in your terminal. A code lasts 10 minutes and works once. If yours ran out, run the command again for a new one." A code that ran out or was answered before the page read it gets the same sentence, because the platform gives one answer for all three, and a link that carries such a code opens this step with the code in the field. After five wrong codes in ten minutes: "Too many wrong codes. Wait 10 minutes and try again." Until then no code is read, a right one included, and none is approved or denied.
2. *Is this your terminal?* In this order:
   - *Where it came from*, as a warning at the top of the card: "Started 2 minutes ago, at 14:04, from 203.0.113.24. Approve only a sign-in you started yourself, just now, on a machine in front of you. Anyone can start one and send you a link with its code, and approving that signs them in as you." The age, the time and the address are the request's own. The warning is there whether the code was typed or came in a link.
   - Two facts. **Code**: "K7Q4-MXAB", and "Your terminal must show this code. It works until 14:14." **App**: "Gremlet CLI · part of Gremlet".
   - *The organization.* With one: "In Gremlet HQ, where you are an owner." With several, **Organization** lists the person's organizations, each with their role in it ("Gremlet HQ · owner", "Side Yard · member"), and under them "The CLI will work in the one you choose and in no other. What it may do is listed for that one." The list is the session's. The page starts in the organization it is in, and what it shows about the code is that organization's answer. Choosing another reads the code again for that one: "Checking the code in Side Yard…" stands in the place of the scopes, Approve is off, and then the scopes are listed for the role there, ticked as on a page just opened. If that read fails, the choice goes back: "Could not check the code in Side Yard, so this is still for Gremlet HQ. Choose it again to try once more." The page never shows one organization above the scopes of another.
   - **What it may do**: "What the CLI asked for. Only what is ticked is granted." Each scope the CLI asked for is a checkbox with the platform's name for it and the platform's sentence. Only read and issues are ticked from the start, when the CLI asked for them. Every other scope waits for the person's tick, even when the role holds it, because a sign-in can come from someone else's terminal. An elevated scope also says, under its sentence, "Elevated: only for a terminal you would trust with this." One the role in this organization lacks is listed, cannot be ticked, and says "Your role does not allow this." With nothing ticked: "Tick at least one.", and Approve is off. When the role allows none of what was asked: "Your role in Side Yard allows nothing of what the Gremlet CLI asks for." A CLI that names no scope asks for all nine.
   - With an elevated scope ticked, a second warning names what was ticked: "It will hold these elevated scopes, which change what teams may do or where they run: workers, teams.manage. Anything that holds the sign-in can use them as you."
   - "The CLI will act as you in Gremlet HQ, within what is ticked and never beyond your role there, until you revoke it in Settings → Tokens. It signs in again after 90 days." Then **Deny** and **Approve**. Approve sends the code, the organization on the page and the ticked scopes, and nothing else is granted. If the platform answers that the sign-in was shown for another organization, nothing was approved: the page reads the code again for the organization that is chosen and the person approves what it then shows.
3. *The answer.* "Signed in. The Gremlet CLI now acts as you in Gremlet HQ. Go back to your terminal. You can close this page." "Denied. Nothing was signed in. You can close this page." "This code no longer works. It ran out or was already answered. A code lasts 10 minutes and works once. To sign in, run the command again in your terminal and use the new code." That one state stands for a code that ran out and for one that was answered elsewhere, when approving or denying finds no sign-in, and an open page turns to it by itself at the time it showed. A failure: "Could not approve it. Try again."

**Settings → Tokens** is a section of the You group, for every member: "Ways to use Gremlet as you from outside this app. None of them can do more than you can."

*Personal access tokens*, with **New token**. A row has the name and the token's last four characters ("build server …k3Qd"), where it is used and what it may do ("CLI and REST · read, issues, usage.read"), its dates ("Created 12 Nov · expires in 12 days · last used today 14:02", or "never used"), and **Revoke**. An expired or a revoked token stays in the list for seven days, dimmed, with Expired or Revoked in the place of its button and when it happened on its last line ("revoked 2 days ago by you"). Empty: "No tokens. Make one for a machine without a browser, or for an MCP client that cannot sign in through one."

*New token* is a dialog with four parts. **Name**: "So you know later what uses it." **Where it is used**: two checkboxes, neither ticked, "MCP clients · The Gremlet tools at /mcp." and "The CLI and REST · The gremlet command and the API." **What it may do**: the scopes the person's role holds, by the platform's names, none ticked; an elevated one says "Elevated: only for a token you would trust with this." **Expires in**: 7, 30, 90 or 365 days, 30 chosen, with "A token always expires. Make a new one then." A refusal names its part: "Give it a name.", "Choose where it is used.", "Tick at least one thing it may do.", "Could not create the token. Try again." Then the token is shown once, under "Copy the token now": "This is the only time the token is shown. Gremlet keeps its last four characters and nothing else.", the token, **Copy** ("Copied.", or "Could not copy the token. Select it and copy it by hand.") and Done.

*Connected apps and CLI sign-ins* lists what the person approved in the organization they are in and that still works, newest first, as `oauth_authorization.list` answers it. Under the heading: "What you allowed to act as you in Gremlet HQ. Revoke one and it is refused at its next request." Someone in several organizations also reads "What you approved for Side Yard is listed when you are in Side Yard.", because the platform lists one organization at a time, and a row therefore names none.

A row has three lines and **Revoke**.

- *Who.* The client's name in quotation marks and beside it its host, in full and monospaced: "“Quill” quill.example.com". Only the platform's own client is named without them: "Gremlet CLI part of Gremlet". "Not verified" stands beside a client that registered itself, whatever it calls itself, so one that registered as Gremlet CLI reads "“Gremlet CLI” gremlet-cli.example.net Not verified" and is not taken for the row above it. A name runs to a hundred characters and wraps. A client the instance no longer keeps is listed under its identifier, as not verified.
- *Where and what.* Where its tokens may be used, in the words of the token rows, "MCP clients" or "CLI, REST and the change stream", then the scopes by the platform's names.
- *When.* "Ends 26 Feb 2027 · Signed in 28 Nov, 10:02 · Last used today 13:40", or "never used". Signing in is shown to the minute, because two sign-ins of one client, two terminals for instance, differ in nothing else.

**Revoke** asks first, and the question says which sign-in. For an app: "Revoke “Quill”?", its host and its mark again, "Signed in 28 Nov, 10:02, last used today 13:40.", then "The app is refused from its next request and has to ask you again. Your tokens and your other sign-ins stay." For the CLI: "Revoke this Gremlet CLI sign-in?", when it was signed in and last used, then "The terminal that holds it is refused from its next request. To use it again, run `gremlet login` there." The buttons are Cancel and **Revoke**. Afterwards the row is gone, because the platform lists only what still works, and a toast says "“Quill” is revoked. It is refused from its next request." A revoke that fails keeps the dialog with "The sign-in could not be revoked. Try again." One that had ended in the meantime leaves the list as well, with "That sign-in had already ended."

The list has its own states, whatever the tokens above it show: "Loading your sign-ins…"; "Could not load this list." with **Try again**; empty, "Nothing is connected. An MCP client or the CLI appears here after you approve it."; and **Show more** under the rows when there are more than a page. The token list says "Loading your tokens…" and "Could not load your tokens." in the same places, as it is built. On a phone a row's lines stack, Revoke is as wide as the row and 44 px high, and nothing is cut at 320 px (17.17).

Revoking cannot be undone, so it asks once. A token: "Revoke 'build server'? Whatever uses this token is refused at its next request. It cannot be undone; make a new token instead." A sign-in is asked about as above.

Two neighbours point here. Settings → Security, under Use Gremlet from another client, says how a client signs in, "An MCP client that can open a browser signs in there, and Gremlet asks you first. For one that cannot, make a token. Either way it acts as you and can do no more than you.", and has a row **Tokens and connected apps**. And where a secret is saved (section 6.8), a value that is a Gremlet token is refused in the platform's own sentence, because a team would then act as a person.

## 7. Keyboard and the command palette

One model on web and desktop. Shortcuts never fire while a text field has focus, except the ones with a modifier.

| Keys | Does |
| - | - |
| `⌘K` | Command palette |
| `C` | New issue |
| `G` then `I` / `S` / `O` / `D` / `P` / `W` / `U` / `,` | Go to Inbox / Issues / Organization / Drive / Projects / Workers / Usage / Settings |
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

The rule is PRD principle and NTF-1: a notification names exactly what the person must do, or it is not sent as a push. Every card in the inbox is a notification the platform raised for one member; a rule per kind says whether it is also pushed to their devices.

| Card | Inbox | Push by default | Its title, as the platform writes it |
| - | - | - | - |
| An ask for me: a question, a secret, a step by hand | Needs you | on | "Answer: Which pool should the teams I hire on demand run on?", "Provide a secret: …", "Do a step: …" |
| An approval, a hire request among them | Needs you | on | "Approve or deny: Merge gremlet#31 into master" |
| A deliverable is ready for my review | Needs you | on | "Review: Launch post, second draft" |
| A run failed, ended needing me, or was refused by its worker, on an issue I am responsible for | Needs you | on | "A run failed: Codex CLI exited with code 1 after 14s" |
| A budget I can raise is used up; an issue of mine is held | Needs you | on | "Raise the budget of Web team: its runs limit is used up" |
| Someone mentioned me | Updates | off | "Mentioned: Mira, the bar turns amber at 80%. Is that the threshold you meant?" |
| Someone reviewed a deliverable on my issue | Updates | off | "Approved: Budget bar on the team page" |
| A budget I can raise reached a threshold | Updates | off | "Budget of Core team at 80% of its run-time limit" |

- **Channels in M1**: the inbox and web push (NTF-2). Settings says that e-mail comes later.
- **What a push shows**: the title and the issue's key, and nothing else. The text of a question, an error or a comment stays on the instance until the person opens it. Tapping the push opens the issue at the card; a person who is signed out signs in first and lands there.
- **One push per issue** is on the screen at a time: a newer one on the same issue takes the older one's place.
- **A push has no buttons** in the first release. Answering from the push, several events as one push, and withdrawing a push whose card was settled elsewhere are in section 14.
- **Web push on an iPhone** works only for an installed web app. Settings says so and shows the two taps: "On an iPhone, add Gremlet to the Home Screen first: Share, then Add to Home Screen. Open it from there and turn push on."
- **Permission** is asked for only after the person presses "Turn on", never on first load.
- The app icon badge and the desktop tray show the count of what needs the person, and nothing else.

**Settings → Notifications** has four blocks, in one column on a phone.

*Push on this device* is a row with its state as a chip and one button. Push is a subscription of one browser, so each browser has its own state:

| State | The row says | Button |
| - | - | - |
| Off | "What needs you waits in the inbox." Under it, **Name of this device**, a field the client fills from the browser and the machine ("Chrome on mira-mbp"): "So you can tell your devices apart. It is set when push is turned on." | **Turn on** |
| Asking | "Answer the browser's question." | |
| On | "On since 28 Nov. This device is 'Chrome on mira-mbp'." | **Turn off** |
| Blocked | "The browser blocks notifications for gremlet.example.org. Allow them in the browser's settings for this site, then turn push on here." | |
| Not available | "This browser cannot receive push." On an iPhone where the app is not installed, the sentence above | |
| Could not turn on | "Push could not be turned on: the browser's push service did not answer." | **Try again** |
| Ended | "Push stopped on this device: the browser ended its subscription. Turn it on again." | **Turn on** |

*Your devices* lists every browser the member gets pushes on, oldest first: its name, "This device" on the one in hand, "Added 28 Nov", and "Last push reached it at 14:02" or "No push has reached it yet". A device whose pushes fail says so: "3 pushes in a row did not reach it. Gremlet waits longer before each try, and removes the device if its push service says it is gone." **Remove** takes a device off the list at once; turning push on there again brings it back. With none: "No device gets pushes yet."

*What is pushed* has a switch per kind of card, in two groups, under "Everything is in your inbox either way. These choose what also reaches your devices." *Asks you to act*, on by default: a question, a secret or a step by hand; an approval; a deliverable to review; a run failed; a run ended needing you; a worker refused to start a run; a budget is used up; an issue is held. *Tells you something*, off by default: someone mentioned you; someone reviewed a deliverable on your issue; a budget reached a threshold. A switch saves at once. The block ends with "These are the defaults." or "You changed these." and **Back to the defaults**.

*What a push shows* is a sample of one, with the sentence about what stays on the instance.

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

**In the app today.** Four things are built, and they are drawn as built (inventory rows 74 to 76):

- *Connect to your instance*, the first start: one card with "Enter the address of the Gremlet instance your organization runs. You can change it later in Settings.", the field **Instance address** and **Continue**. An address that is not one is refused under the field in the app's words ("“gremlet” is not an instance address; use something like https://gremlet.example.com").
- *Sign in*, inside the app: "Sign in to https://gremlet.example.org.", Email, Password, **Sign in**. A refusal is the platform's sentence as it came ("the email or the password is wrong"). Architecture 12.5 and the table below say the system browser; the app asks for the password itself (17.10).
- *This computer*, a page of four cards. **Worker**: "The worker on this computer keeps running in the menu bar when you close the window.", the state, a sentence when the state needs one, then Instance, Worker id and Key fingerprint, and **Pair this computer** while it is not paired. **Pair this computer**, while a pairing waits: "Check these details, then confirm. This computer becomes your personal worker.", Computer, Key fingerprint and Pairing id, the D34 notice ("Agents that run on your own computer run as your operating-system user and are not confined to their workspaces. They can read and change anything you can."), **Confirm pairing** · **Cancel pairing**; the person types no code. **Account**: "Signed in as mira@example.org." and **Sign out**. **Instance**: "This app is connected to https://gremlet.example.org." (before an address is saved, "This app is not connected to an instance."), the address and **Save address**.
- *The tray*: "This computer: Online", which is also the tooltip and is not a button, then **Open Gremlet** and **Quit Gremlet**.

| State | Its sentence, when it has one |
| - | - |
| Not paired | After a revocation: "The platform revoked this computer. Pair it again." |
| Waiting for confirmation | |
| Connecting | |
| Online | |
| Offline | "The worker was stopped." · "The platform does not know this worker. Pair this computer again." · "Another process connected as this worker and took over." · or the worker's own error |
| Running elsewhere | "Another process, such as gremlet worker run, is running this computer's worker." |

The table that follows is the design. Of its rows the app has the embedded worker, its state, and closing without quitting; the rest is not built (17.10).

| Addition | Behaviour | Requirement |
| - | - | - |
| **This computer is a worker** | On This computer the app pairs it: one click, no code. The confirmation shows the host name and key fingerprint and the notice that agents here run as the person's user and are not confined to their workspaces (D34). Starting at login is offered here and is off unless chosen. | DSK-2, WRK-20 |
| **Local worker status** | Workers shows "This computer" first, with what runs here. If the CLI's worker already runs on this account, the app shows that worker's state instead of starting a second one, and says so. | Architecture 12.5 |
| **Tray menu** | The gremlin with the count of open asks. The menu: the instance and its connection; the top three asks, each opening its issue; **This computer**: worker state, workspaces in use, what it works on; **Pause this worker** ("No new runs here; current ones finish"); **Keep awake while teams work**; New issue; Open Gremlet; Quit. | DSK-1, DSK-2 |
| **Closing is not quitting** | Closing the window leaves the app in the tray and the worker connected. The first time, a one-line notice says so. **Quit** with active runs asks: "2 runs are working on this computer. If you quit, they wait and continue when Gremlet starts again. Nothing is lost." Buttons: "Keep running" · "Quit and let them wait". | DSK-2 |
| **Native notifications** | The same events and wording as section 8, through the system's notification centre, with the reversible answer and Open as actions. An irreversible approval's action is "Review and merge", which opens the ask. | DSK-1 |
| **Links open in the app** | `gremlet://<instance>/<path>` opens the matching screen in a tab. | DSK-1 |
| **A native terminal for sign-in** | When the worker is this computer, the sign-in dialog of 6.5 hosts a local terminal and the provider's page opens in the person's own browser. | AGT-4, D36 |
| **New issue from anywhere** (proposed) | A global shortcut opens the New issue box over whatever the person is doing; it closes on send. | not in the PRD; see 16 |
| **First start** | One field: the address of the instance. Then sign-in in the system browser (the app as built asks for the email and the password itself; 17.10). A version too far from the instance's is refused with what to update. | Architecture 12.5 |

Window chrome: the tab strip sits in the title bar; the sidebar's top row leaves room for the window controls on macOS. Everything else is the web layout. The route `/desktop` in the prototype shows the tray as the app has it, the tray as designed, a native notification and the quit dialog, and marks each addition as in the app or not built yet.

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

**What keeps a screen inside a phone.** These rules hold on every screen at 320, 360, 390 and 430 px wide, and the prototype follows them.

- Nothing scrolls sideways except code, diffs, the board, a row of filter chips and a row of tabs. A row that scrolls shows part of the next item at the edge, fades at the edge it continues past, and keeps the selected tab in view.
- A sentence that says what is happening or what to do is never cut. The status line, a queued message, a notice, a banner and an ask wrap; their actions go under the sentence. What may truncate: a title, after two lines where it is the row's own text and on one line where a row only refers to it; the one-line description under a name in a list; a file path, in the middle.
- An issue's header is its key above its title, and the title may take two lines.
- A row of a label and a control wraps: when both do not fit, the control goes under the label and the explanation under both. A row that starts with an icon or an avatar keeps the icon beside the text.
- Buttons and fields are 44 px high; small buttons, a segmented control and a chip that acts are 36 px; text in a field is 16 px.
- Under 350 px a header's switch goes under its title, and tab rows lose padding before they scroll.
- A dialog is a sheet from the bottom. Its close button stays in the top corner, its steps go under its title, and its footer wraps with the main action last; a sentence in the footer gets its own line above the buttons.
- A table becomes cards. In the hiring policy each limit is a card, each scope is a labelled value, and a value that can be edited takes the whole line. In the budget under a managing team each team is a card with what was carved for it, what it used and its action.
- A login's row on a worker's page is its state, then what it means, then its button. A routing rule is its sentence with Edit and Remove under it.

Checked in an emulated phone browser at the four widths. It has not been checked on real devices.

## 14. Designed for later

These are not M1, and the layout already has a place for each, so adding them moves nothing.

| Later | Where it goes |
| - | - |
| Queue delivery, edit a sent message (RUN-5 P1, RUN-15) | The delivery menu and the pending strip; the receipt line gains "edited" with the earlier version one click away. |
| Comment-level controls: mute, aside (ISS-3 P1) | The first chip of the composer, next to "Note for people". |
| Run panel: processes, previews (RUN-12), inline diff comments (RUN-13) | New tabs of the context pane; Changes gains a comment gutter. |
| Team digest and the organization digest (TEAM-12) | The top of the team's Chat tab and of the inbox. |
| Pins, folders, bulk actions, saved views (ISS-2 P1) | The filter row of Issues; pinned issues above the Teams section of the sidebar. |
| Goals, routines (WEB-3) | New entries in the sidebar's first group, where the Drive already has its own (6.12), and new tabs on a team. |
| An editor for deeper template trees (ORG-2 P1) | Settings → Team templates: "Change the tree" (6.4) goes below the first level, to nest a tree under a tree and change a child's own entries in place. The first release changes one level and takes deeper trees by file. |
| Routines in a template | "In it" on a template, and "What goes in" when a team is saved as one. |
| Bringing an archived team back | "Bring back" on a row of the Archived list on a project's Teams tab. The first release archives for good. |
| A pull request's draft state, its checks and whether it can merge | The pull request's card, its row in the Overview pane and its line in the strip of the Changes view (6.1), once a person can read them (17.5). A merged pull request then shows the change as merged. |
| Other ways to read a change: a changed document that is not a deliverable read rendered (17.5), pictures side by side, generated files folded, a side-by-side diff, the unchanged lines between hunks | The header of a file's block in the Changes view, as a switch or a fold on that block. |
| Pan and zoom on the chart, moving a team by dragging | The chart's own canvas. M1 folds branches and falls back to the outline. |
| Effective permissions (GOV-13 P1) | A view on a team's settings and on a member's row, in the layout of Effective context (6.8). |
| Recent history only, as a fetch shape (WRK-23 P1) | The third choice of "What is fetched" on a project's Workspace tab, drawn disabled in M1. |
| The inbox by one written rule (NTF-4 P1) | The same three tabs; workers to reconnect join Needs you, and Waiting on others gets its read (6.3). |
| Quiet hours; answering from a push; several events as one push; e-mail | Settings → Notifications gets a Quiet hours row and an E-mail column; a push gets the reversible answer as a button; the platform groups what happens on one issue within a minute (section 8, 17.6). |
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
| 6 | The context pane has five tabs: Overview, Session, Changes, Terminal, Context. | Result, record, diff, instructions: the four things asked about a run, and since D71 a terminal into the workspace for the people who may open one. |
| 7 | The inbox has three tabs: Needs you, Waiting on others, Updates. | Only the first interrupts; the second answers "why is my work stuck"; the third is optional reading. |
| 8 | Reversible answers apply at once with a 5-second Undo; irreversible ones need a second press on the same button, never a dialog and never a gesture. | Speed for the common case, friction exactly where a mistake is permanent. |
| 9 | People are round, gremlins are square; a team is shown by its lead. | One glance tells who is speaking. |
| 10 | Gremlin avatars are generated from the name: a 12 by 12 mirrored pixel grid in one of ten hues, with two moods (awake, asleep). | Every agent gets a face with no artwork to commission; names stay recognisable at 16 px. |
| 11 | An open-tabs strip inside the app. | Following several issues is the normal case; it is on in the desktop app and optional on the web. |
| 12 | The sidebar is a tree: projects, and each project's teams under it. A project has a page of its own with its teams, issues, context and settings. | The owner decided that a team belongs to one project. The navigation shows that containment instead of two parallel lists. |
| 13 | Logins live on the worker's page and API keys in the organization's settings, and limits appear read-only wherever they affect work. | A login belongs to a worker and a key to the organization (D67); showing limits in place stops surprises. |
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
| 38 | The hiring policy is one table with a column per scope and a last column, "In force". The same table is shown for the organization, on a project and on a managing team. | Three policies must all allow a hire. A person who edits one needs the other two and the result beside it, not on three pages. |
| 39 | A project's part of the hiring mode is one switch. | A project can only refuse hires (D62). A selector of modes there would offer choices that do nothing. |
| 40 | The budget under a managing team is one stacked bar whose last part is "left to carve". | That figure is what the next hire is checked against, and it is the one a person cannot read off a list of budgets. |
| 41 | A hire request is the ask card with a number, a state and a history. It has no page of its own: it is reached from its issue, from the inbox, from the managing team's Staffing and from the team it made. | A request is about one issue and one team. A list of requests in the navigation would be a second inbox. |
| 42 | One component lists everything a hire or an import creates, under the same headings in the import preview, the hire review and the hire request. Defaults are a list of their own, the last one, and it says so when it is empty. | ORG-16 forbids silent defaults. A person can see that nothing was filled in only if the place where it would be listed is always there. |
| 43 | The workspace policy has a tab of its own on the project, and its controls are named for what a person gets, not for the git feature. | Large repositories are a first-release need (D61). These settings decide whether a machine can hold the work at all, and most people who must set them do not know what "blobless" means. |
| 44 | "What applies to a team on a worker" resolves the policy on the page, with the source of every value. | Three levels of override are safe only when the result can be read without working it out. |
| 45 | Waiting for a shared checkout, parking and reader copies ask nobody and raise no card. A full disk does. | The first three clear by themselves. A full disk does not, and a run held in silence is the failure D63 exists to prevent. |
| 46 | A team that writes has no mark. **Reads only** and **No checkout** are chips. | A mark on the usual case would be on almost every team. The exception is what a person looks for. |
| 47 | One sentence per cause, printed unchanged in New issue, on the issue, on the issue that waits on it, in the inbox and in the status line. | A person who reads two wordings assumes two problems. |
| 48 | A cause that needs a person raises a card, in amber. A cause that clears with time raises nothing and is stated in neutral. One cause is one card per member. | Otherwise a budget that runs out under a tree of issues fills an inbox with the same decision, and a limit window that ends in an hour interrupts people for nothing. |
| 49 | "End the run now" is an alert dialog that says line by line what is given up and what is kept. Stopping a run on a worker that answers stays the ordinary Stop. | It is the one action that abandons work in progress on purpose, and it must not be mistaken for Stop. |
| 50 | A no-progress hold offers "Resume, hold after 10" beside Resume. | RUN-16 allows resuming with a higher count. A number on the button saves a visit to settings for one exception. |
| 51 | The theme switch for one device sits under the gallery and is off by default. | The synced choice is the default of CLI-3. A device that differs is the exception, and it should be one visible switch, not a second gallery. |

## 16. Open product questions

Places where the design needed something the PRD did not say, or said differently, when the question was written (v1.3, unless a row names a later version). PRD v1.4 and v1.5 answered several of them; those rows end with the answer and stay for the record. Nothing here was decided by this document; the prototype shows the proposal in each case.

| # | Question | What the PRD says | What the design proposes |
| - | - | - | - |
| 1 | Which visual direction? | 7.1 leaves the identity open. | Answered by the owner on 2026-12-01: not one direction but many themes that a person switches between. Twelve are built in ([themes.md](themes.md)); the three directions are among them. What is left of the question is number 18. |
| 2 | Is there an assistant called Gremlet? | 7.1: "The default assistant a new user first talks to is called Gremlet." | Before a worker and an account exist nothing can answer, so first run is a checklist. Either the first Management team's lead is named Gremlet by default, or the sentence in 7.1 goes. |
| 3 | Can a team's harness be changed after hiring? | D50 says rules and memory "survive a change of harness"; no requirement describes the change. | Not offered in M1. If wanted: allowed while the team has no active run, with open issues continuing in new sessions seeded from their conversations (as D32), stated in the dialog. |
| 4 | Where does a company-wide team live? | The owner decided on 2026-12-01 that a team belongs to one project. The PRD (v1.3) still describes teams beside projects: TEAM-1 gives a team a "default project". | Teams form a tree, and a team works in its parent's project unless it has its own. So a company-wide managing team lives in a project of its own with no repository (NCW-1) and sits above the teams of the other projects. A small organization can keep its managing team in its one project, as the sample data does. **Answered** (D58, D59): the PRD now says the same. |
| 5 | Should a budget in currency pause work when the cost is an estimate? | GOV-1 allows currency "where cost is reported"; a subscription reports none. | Yes, labelled "Estimated cost"; or make estimated-cost budgets alert-only. |
| 6 | Waiting on others, and Updates. | NTF-1 defines the inbox as what needs the member. | Two more tabs built on the same read state; Updates covers issues the member is responsible for until following (P1) exists. |
| 7 | Nudge. | Not in the PRD. | A button on an ask that waits on another member; it mentions them, once per hour at most. **Withdrawn**: asks as built have none. The card is disabled with the reason, and a person who may update the issue takes it over (4.3). |
| 8 | Quiet hours. | NTF-2 has rules by event type, not by time. | A personal setting; asks still land in the inbox. |
| 9 | A global shortcut for New issue in the desktop app. | DSK-1 lists notifications, tray, deep links. | Section 12; P1 is fine. |
| 10 | Keep awake, and drain, as tray controls. | WRK-20 puts keep-awake in worker settings (P1); architecture 12.5 has pause in the tray. | Both in the tray and on the worker page; keep-awake can wait for P1. |
| 11 | Queue in the delivery menu. | RUN-5: queue is P1. | The prototype shows it; M1 ships Steer and Interrupt, and the menu gains Queue later. |
| 12 | Status art. | 7.1 lists working, waiting, sleeping, stuck. | The generated avatars have awake and asleep; "stuck" and larger illustrations for empty states are not drawn yet. |
| 13 | "Copy as command". | CMD-2 makes every operation a command; nothing asks the interface to show it. | A menu item on dialogs; cheap once commands are generated. |
| 14 | May a team create an issue in another project? | TEAM-5: teams work with each other through the tracker. Projects are not mentioned. | Yes, within what the creating team may see. The issue belongs to the receiving project and gets its key. Not drawn. **Answered** (D62): yes, within its visibility and the reporting lines (TEAM-5). |
| 15 | Can a team be moved to another project? | Not in the PRD. | Not offered. Save the team as a template and hire it there; its memory does not travel (ORG-2). **Answered** (D62): a team is never moved between projects (ORG-1). |
| 16 | Should a template change be offered to the teams hired from it? | ORG-2 describes export and import, not a link between a template and its teams. | No link in M1: hiring is a copy. Later, an ask on each team that shows the difference. **Answered** (D62): a hired team is a copy that names its template version, with no propagation in the first release (ORG-1). |
| 17 | When an issue moves to another project, does its key change? | ISS-1: the key is the project prefix and a number, and keeps working after the issue is archived. | It gets a new key, and the old one keeps resolving. Not drawn. **Answered** (D62): so, and only a person moves an issue between projects (ISS-4). |
| 18 | Which theme does a new member start with? | CLI-3 has light and dark themes (P1) and nothing about more. | Soot, in the mode of the device. It is also what the public site and screenshots show. **Answered** (D64): Soot, which the owner confirmed on 2026-12-01 (CLI-3). |
| 19 | Can a member make a theme of their own? | Not in the PRD. | Not drawn. The rule that completes a theme from a few colours and holds its contrast ([themes.md](themes.md)) is what such an editor would stand on: pick the page, the text and the accent, see the result, save it under a name. PRD v1.5 has a default that the owner has not confirmed: no member-made themes in the first release, and a theme format that allows them later (CLI-3, PRD section 13.2). |
| 20 | Can an organization set the theme its members start with, or add its own? | Not in the PRD. | Not drawn. The theme stays personal; an organization default would only change the answer to 18 for that organization. |
| 21 | Does the theme follow a person to their other devices? | CLI-3 (v1.5) has a default that the owner has not confirmed: the choice is the member's preference, follows them to their other devices, and can be overridden on one device. | The design follows that default (6.8). It first proposed keeping the choice on the device; the switch for one device keeps what that was for, a phone and a desk screen that want different themes. |
| 22 | Do code and diffs take their highlighting colours from the theme? | Not in the PRD. | Diff colours already do (`diff-add`, `diff-del`). Syntax highlighting is not designed; it needs a small set of code tokens per theme. |
| 23 | One organization key per harness, or one per provider? | PRD v1.8, AGT-4 and D67: one key per harness, "per provider where a harness has several". | When this was asked the platform held one key per harness, and oh-my-pi's key named its provider. **Answered** by PRD v1.9 (AGT-4): the organization holds one key per provider for oh-my-pi (Anthropic, Google, OpenAI), and a run takes the one for the provider of its lead's model. The platform has it (TMW-99), and 6.8 draws it. |
| 24 | oh-my-pi signed in to several providers on one machine. | PRD v1.8. D67: a worker has one login per harness. D28: an oh-my-pi team may use any subscription login oh-my-pi offers. D70: the login is the one already at the harness's standard place, and oh-my-pi keeps several providers' logins there at once. | When this was asked, a worker's oh-my-pi login named one provider, chosen before the notice from Anthropic and OpenAI. **Answered** by D28 and D67 together: the choice lists every provider oh-my-pi is signed in to on that worker, each with its own notice, and one of them is the worker's oh-my-pi login at a time. Several at once is not planned. The design draws it so (6.5), and the platform has it: each provider's login has its own notice, one login whose notice was read is the chosen one until someone chooses another, and a team whose models are another provider's waits unless an organization key serves it (6.11). |

## 17. Assumptions

Where the owner's decisions and the PRD are silent, the design had to assume something to draw a screen. This section lists every such assumption with where it stands. 17.1 holds the assumptions about staffing and the team tree, which have all been judged. 17.2 holds the ones made while drawing the hiring policy, hire requests, the workspace policy, repository access and the guards, which nobody has judged yet.

### 17.1 Staffing and the team tree

On 2026-12-01 the owner decided that a managing team may hire teams by itself within a limit, and that teams and templates are hierarchical. The decisions left the points below open, and the design had to assume something to draw a screen. The assumptions were then compared with the PRD draft that carries the two decisions. The Status column says where each stands:

- **Settled**: the PRD draft says the same, or adopts what is drawn here.
- **Corrected**: an existing rule of the PRD decides the point differently, and the design was changed to follow it. The row gives the corrected reading.
- **Decided**: the PRD draft and the design differed, or the draft was silent, and the point went to the owner. He decided every one of them on 2026-12-01 (D62). The row says what he decided and what the design changed.

No row is left with the owner.

| # | The decisions do not say | The design shows | Where it shows | Status |
| - | - | - | - | - |
| 1 | Where the limit on the number of teams is set: on the project, or on each branch of the tree. | On the managing team, as a range per kind of team under it (standing, and up to). Each range names the project its teams are hired into. There is no separate "most teams" number on the project. | Team settings → Staffing; the line on the project's Teams tab | Settled. Since PRD v1.4 a project and the organization also have a hiring policy (ORG-13). It limits hires as a whole and stands beside the ranges; it is not a second range. |
| 2 | What the ceiling in money is. | The project's budget. A hired team's budget comes from inside it; when it does not fit, the hire becomes an ask. No separate staffing budget. | Staffing → Budget; the ask's Budget line | Decided: the project's budget by default, and a ceiling on the managing team's subtree as an option (D62, ORG-14). The design gained that choice and the budget each hire carves (6.4, Budgets along the tree). |
| 3 | Whether the hiring mode belongs to the project or to the managing team. | To the managing team. A managing team that staffs two projects has one mode. | Staffing → Mode; Add a project → Staffing | Decided as drawn: the mode is the managing team's, and a project can refuse hires into it (D62, ORG-13). The design gained the project's switch. |
| 4 | Who is responsible for a team hired on demand, and who pays for its runs. | The member responsible for the managing team becomes responsible for the hired team. Its runs are paid like any run, by the member responsible for the issue, which for delegated work is whoever is responsible for the parent issue. The ask's Pays line names that person. | Staffing → Hired teams run on; the ask's Pays line | Corrected. The first drawing said hiring spends the limits of the managing team's responsible member. |
| 5 | Which worker such a team runs on, and what happens when none is free. | The project's default pool unless staffing names another. A busy worker is ordinary queueing: the hire goes ahead and its run waits. The hire becomes an ask only when the team could never run, because the pool has no worker or no signed-in account. | Staffing → Hired teams run on; the ask's Runs on line | Corrected. The first drawing asked whenever no slot was free. |
| 6 | When a team hired on demand is dismissed, and what is kept. | After a set time with no open issue (a day by default), never below the standing number. Its issues, conversations, sessions and memory are kept, and "Hire again" restores the team with them. | Staffing → Dismissal; the banner; Dismissed on the project | Decided as drawn: dismissed automatically after an idle period, a day by default, as well as by hand (D62, ORG-10). The period is a row of the hiring policy. |
| 7 | Whether a person can keep a team that was hired on demand. | Yes: "Keep this team" makes it a standing team and raises the standing number by one. | The banner on the team page | Decided as drawn, with a bound: a person can keep such a team as a standing team, never above the top of its range (D62, ORG-10). |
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

Two earlier calls of this document are judged together with these. An issue keeps its project as its own field, and only that project's teams can be given it (decision 21): decided. A team assigns an issue only within the issue's project, and a person can move an issue to another project, where it gets a new key and the old one keeps working (D62, ISS-4). The issue's menu has "Change project" for that; its dialog is not drawn. A managing team needs no project of its own unless it stands above several projects (question 4 in section 16): settled, the PRD says the same. The owner also decided that a managing team's authority covers the teams under it in other projects (D62, TEAM-19), which the design states under Staffing (6.4).

### 17.2 Hiring policy, hire requests, workspaces, repository access and guards

The PRD states these requirements since v1.4 and v1.5 (ORG-13 to ORG-16, TEAM-19 to TEAM-21, WRK-22 to WRK-27, ISS-15, RUN-16, RUN-17, AGT-19). The points below are details they leave open. A row has the status **Assumed** when the PRD is silent, the design picked what is drawn, and nobody has judged it; each can change without moving anything else. A row is **Resolved** when a recorded decision settles it, and the status names that decision.

| # | The PRD does not say | The design shows | Where it shows | Status |
| - | - | - | - | - |
| 20 | What the period of "hires per period" is. | A count and a period: a day, a week or a month. | Hiring policy → Hires in a period | As built: the limit carries its period. |
| 21 | In what the largest budget for one hire is measured. | Up to four figures, each optional: hours of run time, tokens, runs and cost. A hire must fit each one that is set. | Hiring policy; the request's Counts against | As built |
| 22 | Whether every row of the hiring policy can be narrowed by a project and by a managing team. | The numeric limits and who answers can, in all three places. The idle time before dismissal is set by the organization and by a managing team, not by a project. The mode is set by the organization and by a managing team; a project only refuses hires. | Hiring policy, the project and team tables | As built |
| 23 | How a hire request is named and where requests are listed. | A number per organization ("H-7"). Listed under the managing team's Staffing for the week; no list of all requests. | Team settings → Hire requests | Assumed |
| 24 | Whether a person sees a draft. | Yes, read-only, marked as still being written, with nothing to answer. | The request dialog | Assumed |
| 25 | Whether a person can change a request before approving it. | No. A reply asks for the change, and the managing team sends a revision. | The request card | Assumed. ORG-15 describes the reply and no edit. |
| 26 | Whether importing a file hires anything. | No. Importing adds templates; hiring is a second step that shows the same lists resolved for a project. "Add and hire…" joins the two. | Import a template | Assumed |
| 27 | What happens when an imported file brings a template version that is already here. | Identical: it is listed as "already here, the same" and not added twice. A different text under the same version is not drawn. | Import → Templates it brings | **Resolved** (ORG-16, D60; architecture 9.11): an identical version is skipped, as drawn, and a different text under the same version is a conflict, which the import refuses. |
| 28 | Which of a team and a worker is the more specific scope of the workspace policy. | The team: a team's setting wins over a worker's, and a worker's over the project's. | Workspace → Where it differs | **Resolved** (D61; architecture 7.7, ADR-0035): a team's setting wins over a worker's, and a worker's over the project's, as drawn. |
| 29 | Which fields a worker and a team would override in practice. | A worker: the mode, the disk budget, the place of an existing checkout. A team: its paths. The data allows any field. | Workspace → Where it differs | Assumed |
| 30 | Who may free disk space on a worker, and what may be removed. | Whoever may change the project's workspace policy, and an admin. Only kept build output has Remove; saved work of parked issues and anything in use never does. | What holds the space | Assumed |
| 31 | Whether a held run starts by itself when space is freed. | Yes, at once. | The disk dialog's toast | Assumed |
| 32 | How long placement waits for a worker that has the repository. | A setting of the project, 10 minutes in the sample. | Workspace → Limits on each worker | **Resolved** (D61; architecture 7.7): `max_cold_wait` is a field of the project's workspace policy, 10 minutes by default, as drawn. |
| 33 | Who is named as able to clear a cause. | At most two: the nearest person with the right over that cause (who paused, who is responsible for the team, who owns the worker, who set the budget) and "an admin". | The statement; Stuck below → Who can clear it | Assumed |
| 34 | What "resume with a higher count" offers. | One button with twice the count ("Resume, hold after 10"). Any other number is set in Run guards. | The no-progress card | Assumed |
| 35 | Where the guard values are narrowed for a team. | In Settings → Run guards, in a list of teams, not on each team's settings. | Run guards → Narrower for a team | Assumed |
| 36 | Whether the times after which a run "needs recovery" are settings. | Not in the interface. They are the platform's. | Run guards | Assumed |
| 37 | What a person can do with the work an ended run left on its worker. | Apply it to the workspace, look at it, or discard it. Until then it is kept beside the workspace and applied to nothing. | The card "mira-mbp is back" | Assumed. RUN-17 says it is offered as a separate checkpoint. |
| 38 | Whether a late usage report notifies anyone. | No. It is counted, and the card of the returned worker mentions it. | The card "mira-mbp is back"; Usage | Assumed |

### 17.3 The first release: a blank team, templates, the project's tree and changes

The requirements decide most of these four areas (US-09, US-15, US-16, US-18; ORG-1 to ORG-3, ORG-16; TEAM-13). The points below are what they leave open. Each takes the plainest reading, and none is decided by the owner.

| # | The requirements do not say | The design shows | Where it shows | Status |
| - | - | - | - | - |
| 39 | Where a team without a template is hired, and what the action is called. | In the hire dialog, as **Blank team**, the first choice. The action stays "Hire a team". | Hire, step 1 | Assumed. The product has a dialog of its own, "Add a team", and is being brought to this. |
| 40 | Whether a blank team has a review step. | No. Its form is everything that is created. | Hire, a blank team | Assumed |
| 41 | How the lead's model is chosen. | From a list of what the harness offers with the credential the team will run on. | Hire, a blank team | Assumed, and after the first release: no operation lists the models a harness offers with a credential yet, so the product's dialog keeps typed text. |
| 42 | Whether saving a team as a template makes a draft. | No. It publishes a version at once. | Save as a template | Assumed |
| 43 | Which version of a template a person hires. | The current one. Older versions are read, not hired. | Team templates → Versions | Assumed |
| 44 | How deep a tree is changed in the browser. | One level, and every change is a new version. Deeper trees come as a file. | Team templates → Change the tree | Assumed (ORG-2 leaves the editor to P1) |
| 45 | What an export packs. | The current version and every template it refers to, at the pinned versions. An older version is not exported from the browser. | Export | Assumed |
| 46 | Whether archiving a template can be undone, and what it does to what is hired. | It can be brought back. Teams hired from it and trees that pin it are not changed. | Archive a template | Assumed |
| 47 | What changing a team's place in the tree is called. | "Change who it reports to". "Move" already means moving a team to another worker (TEAM-10). | The tree's menu; team Settings | Assumed |
| 48 | What changes when a team reports elsewhere. | Only the reporting line. Its project, issues, worker, rules, budget and who pays stay. The teams under it move with it. | Who a team reports to | Assumed |
| 49 | Whether a team hired on demand can be put under another team. | Not until someone keeps it: it counts against its managing team's range and holds a budget carved from it. | Who a team reports to | Assumed |
| 50 | What archiving a team does to its open issues and to a live run, and whether it can be undone. | Open issues stay in the project with no team and wait. A team with a live run is archived only after the run ends or is stopped. Archiving is final. | Archive a team | Assumed, and as built: archiving is refused while a run is live, leaves the open issues unassigned, and is final. |
| 51 | Where a person acts on a team's place. | In a row's menu on the project's tree and in the team's Settings. The organization chart keeps Hire only. | Project → Teams | Assumed (TEAM-13 makes acting from the chart P1) |
| 52 | How much of an edit the conversation shows. | The first 24 lines, then "Show all". A collapsed work block shows none. | An edit as a diff | Assumed, and as built |
| 53 | How a diff is laid out. | Unified, long lines wrapped, the lines between hunks not opened, no side-by-side view. | Changes | Assumed |
| 54 | Which report and which scope the Changes view opens on. | The latest report; Not committed when it has files, otherwise Committed. | Changes | Assumed |
| 55 | What the strip says of a branch with no commit. | No mark: there is nothing to push. | Changes → the strip | Assumed |

### 17.4 Staffing as the platform has it

The platform now has the hiring policy, hire requests, and the dismissal of teams hired on demand, and the drawing follows it. The points below are what the platform leaves to the interface, or where the first drawing and the platform differed. Rows 60 and 62 are settled by ORG-10; row 57 is marked as the owner's if it is to change.

| # | Open | The design shows | Where it shows | Status |
| - | - | - | - | - |
| 56 | How the ask for a worker is told apart from any other manual step. | By how its text starts. The browser draws it as a card of its own, "Cannot hire yet", with three links that clear it. | The capacity ask | Assumed |
| 57 | Whether a person's own hire may pass a limit with nobody else asked. | Yes. The limit's line warns, and the dialog says "You are the one who would be asked, so it goes ahead when you press Hire." | A person hires one team | As built. A different rule would be the owner's decision. |
| 58 | Who answers a hire request when the policy names nobody, and whether an admin can answer in their place. | The member responsible for the issue, and only that member. An owner or admin answers by taking the issue over. | The request card | As built. The first drawing said "an admin can always answer". |
| 59 | Whether keeping a team can be undone. | No. Keep asks first and says so. | Keep this team | As built: nothing turns a standing team back. The first drawing had one press with Undo. |
| 60 | Whether a team kept above the top of its range is refused. | Yes, in the Keep dialog, as ORG-10 requires. | Keep this team → above the range | Settled by ORG-10 (2026-12-01). The platform's refusal is being built. |
| 61 | Whether a team's ranges can be changed on the team. | No. They are the numbers of the template version the team was hired from, shown as text with a link to the template. | Staffing → ranges | As built. The first drawing had two fields per range. |
| 62 | Whether a team a person hires from a range is a standing team. | Yes. It is not dismissed when idle, and its managing team cannot dismiss it. | A person hires one team → Afterwards | Settled by ORG-10 (2026-12-01): a team hired by a person is a standing team. The platform hires it on demand today, and that is being changed. |
| 63 | Whether a hire needs an issue. | A managing team's hire names the issue it is for. A person's own hire may leave it out. | A person hires one team → For | As built |

The drawing also shows things the platform does not carry yet. They stay drawn, and the web client shows the fallback until the platform has them:

| Drawn | Until the platform carries it |
| - | - |
| A request's number ("H-7") | "Hire request" with the team's name; the banner links to "the hire request" |
| "revision 2" and what came before it | A denied request and the one that follows it are two rows |
| The reason in words under For | The issue the hire is for, alone |
| The History with a time per step | Three lines: created, submitted, decided |
| Runs on: free slots, and that the harness is installed there | The worker or the pool by name |
| The two budget lines of Counts against | Read from the hiring policy in force and from the managing team's budget; the request lists the four counted limits |

### 17.5 Deliverables, review, documents and pull requests as the platform has them

The platform now has deliverables with their review, the two texts of a document deliverable, the pull requests an issue owns, and the compaction events with the team's threshold. The drawing follows it. Nobody has judged the rows below. Rows 64 to 66 say how the product works, so a different rule would be the owner's decision.

| # | Open | The design shows | Where it shows | Status |
| - | - | - | - | - |
| 64 | Whether approving a deliverable needs a second press. | No. One press opens an optional comment and Approve sends, because approving merges nothing and changes nothing outside the issue. | A deliverable → Approve | Assumed |
| 65 | Who may review a deliverable. | Anyone who may read the issue, not only its responsible member. The card in the inbox goes to the responsible member. | A deliverable's card | As built. A narrower rule would be the owner's decision. |
| 66 | Whether a team may review a deliverable. | No. Only people review; a managing team comments. | A deliverable's card | As built. A different rule would be the owner's decision. |
| 67 | Whether asking for changes needs a comment. | Yes. Send is off while the field is empty. Approving takes one or none. | A deliverable → Request changes | As built |
| 68 | What "What changed" compares a document with. | The text the change replaced in the repository, not an earlier deliverable of the same file. | The document view → What changed | As built |
| 69 | How a rendered document treats markup and pictures. | Markdown is rendered and nothing else: raw HTML is shown as text, and a picture is a frame with its name. | The document view | Assumed. The platform sends the text only. |
| 70 | Whether the pull request's line says that its commit differs from the report's. | Yes, and which is ahead, from the two commits. | Changes → the strip | Assumed |
| 71 | Where the size at which a session is compacted is set. | On the team, one number for all its agents; empty leaves it to the harness. | Team settings → Compact the context at | As built |

The drawing also shows things the platform does not carry yet. They stay drawn, and the web client shows the fallback until the platform has them:

| Drawn | Until the platform carries it |
| - | - |
| On a pull request's card and its row in the Overview pane: "+412 −38", "5 of 5 checks passed", each check with its duration, "Passed at 9c41e7a"; anywhere, draft and whether it can merge | The number, the state and the commit. The counts come from the change report. What CI said is in the conversation: the run a CI result started names it. A person cannot read a pull request or its checks yet; the platform is to open both reads to members. |
| **Read rendered** on any document in Changes | Only a document that is a deliverable is read rendered. A file's entry carries the hashes of its two texts, and nothing returns the texts by file yet; the platform is to add that read. |
| "Management reviews gremlet#30" as the state of a team's work | Nothing: a team reviews by commenting |
| A document as the deliverable of an issue in a project without a repository (LCH-12) | A document deliverable is a file in a repository. In a project without one a team submits a link, until the Drive exists. |
| "Changes since draft 1" on a document | What changed compares with the text the change replaced |
| Pictures in a rendered document | A frame with the picture's name |

### 17.6 Notifications and the inbox as the platform has them

The platform now keeps a notification per card and member with its read and settled state, the two counts, a push rule per kind, and a push subscription per browser. The drawing follows it. Nobody has judged the rows below. Rows 72 and 73 say how the product works, so a different rule would be the owner's decision.

| # | Open | The design shows | Where it shows | Status |
| - | - | - | - | - |
| 72 | Which number the badge shows: what needs the person, or everything unread. | What needs the person, on the sidebar, the bottom bar, the tab and the app icon. Unread updates show as a dot on the Updates tab. | The shell; the inbox | As 6.3 and section 8 already say. The platform serves both counts. |
| 73 | Whether a mention is pushed by default. | No. It is in Updates, and the member can turn its push on. | Settings → Notifications | As built. The first drawing had it on. |
| 74 | Whether reading a card that asks me to act removes it from Needs you. | No. It stays until it is settled; reading only takes its mark away. | The inbox | As built |
| 75 | What Updates holds. | What asks nothing, and the cards that needed me and are settled. A card that still needs me is only in Needs you. | The inbox → Updates | Assumed. The platform lists everything in one list; the client leaves out the cards that are in Needs you. |
| 76 | Whether marking everything read can be undone. | No. It says how many it marked, and each row can be marked unread again. | Updates → Mark all as read | Assumed |
| 77 | Whether removing a device asks first. | No. Turning push on there again brings it back. | Settings → Your devices | Assumed |
| 78 | How much of a card a push carries. | Its title and the issue's key. The excerpt stays on the instance. | A push | As built |

The drawing also shows things the platform does not carry yet. They stay drawn, and the web client shows the fallback until the platform has them:

| Drawn | Until the platform carries it |
| - | - |
| The answers of an ask, an approval, a review or a hold on its row in the inbox | A notification does not say which ask, approval, deliverable or hold it is about. The client matches it to the member's open requests on that issue by kind; where more than one fits, the row has **Open the issue** (`/inbox?ntf=plain`). |
| Who asks: "Core team asks to merge" | The avatar of the issue's team, a word for the kind, and the title as the platform wrote it |
| Titles in the person's language | The title as sent, which is English. The web client now words them itself (17.13, row 157). |
| **Waiting on others** | Two tabs. Nothing lists what is mine and waits on someone else (NTF-4, P1). |
| A number of unread updates | A dot on the tab |
| How a card was settled, and by whom | "Settled at 14:09." The platform and the web client now have it (17.13, row 156). |
| Updates that no kind of card carries: an issue finished, a team was hired, issues were created under mine, a limit made a team wait; the card for a worker that needs signing in | Not listed |
| Quiet hours | Left out. Nothing holds the hours, and delivery does not know them. |
| Answering from the push; several events on an issue as one push; a push withdrawn when its card is settled elsewhere | A push opens the issue. Every card is pushed, and the newest on an issue is the one on the screen. |
| Renaming a device | The name is set when push is turned on |

### 17.7 The Drive as the platform has it

The platform now has a Drive per organization, project, team and member, with versions, history, restore, the reserved names and the operator's quota. The drawing follows it. None of the rows below changes what the platform does. Row 80 is settled; nobody has judged the others.

| # | Open | The design shows | Where it shows | Status |
| - | - | - | - | - |
| 79 | Where the Drive lives. | An entry of its own in the sidebar's first group, the first row of More on a phone, and one screen for every Drive. | The shell; 6.12 | Assumed. Section 14 gave it this place. |
| 80 | Whether a Markdown file is shown rendered. | Yes, with a switch to its source, by the rules of the document view. | A file | Settled (2026-12-01): rendered, with the web client's own Markdown renderer. |
| 81 | Whether a save may cover a version the person has not seen. | No. Every save from the interface names the version it started from. A newer one stops it and shows who wrote it; the person may then save theirs on top, and both are kept. | Writing | The platform refuses a stale write when the version is named. Always naming it is the design's choice. |
| 82 | Whether deleting a file asks first. | No. It applies at once with Undo, because every version is kept. While a restore still counts against the quota it asks first on a full Drive, as a fallback (6.12). | A file → Delete | Assumed |
| 83 | Whether restoring asks first. | No. It makes a new version and says which. Restoring another undoes it. | History | Assumed |
| 84 | What someone sees on a Drive they read and cannot write. | Everything, history included, without New file, Upload, Edit, Delete and Restore. | The organization's Drive as a member | As built |
| 85 | Whether the kept names are shown. | Yes: three locked rows in a block of their own after the files, at the top level of every Drive, leading to Context. | A Drive | Assumed. As built they hold no files, and every write under them is refused. |
| 86 | How a member's Drive says who else reads it. | In a line set apart above its files, on every visit. | Mine | Assumed. The platform's own descriptions say the same. |
| 87 | What a full Drive still lets a person do. | Read everything and try a write, since a small file may fit. The card says the quota is the operator's and that deleting frees nothing. | The Drive | As built |
| 88 | The units of a size. | 1024, written B, KB and MB. | Everywhere | Assumed. The platform's sentences say MiB. |

The drawing also shows things the platform does not carry yet. They stay drawn, and the web client shows the fallback until the platform has them:

| Drawn | Until the platform carries it |
| - | - |
| The "Drive is full" card before anything was refused, and a meter of what is used (`?drv=meter`) | There is no read of the bytes used or of the quota. The card appears after a write or a restore was refused in this session, with the platform's sentence under it as it was sent (`?drv=full`). |
| A restore, and the Undo of a delete, on a full Drive | A restore still counts against the quota, though it stores nothing new; that is being changed. Until then a restore is refused with the card's sentence (`&hist=1&drv=nofit`), and Delete asks first while the Drive is known to be full (`dialog=drive-delete`). |
| The mark on a folder's row that the current version replaced a newer one | A listing does not say so. The bar on the file and the row in History stand, because reading a file returns its version. |
| A version that replaced a newer one at all; the Drives' paths in a workspace; the card on the issue for files a run could not write back | Drives reach workspaces in a later package. Until then no version replaces a newer one, the second line of a Drive's heading is left out, and a run's note is text. |
| "Run 3 started from version 3" | The version a run started from is not kept. "Run 3 wrote this while version 4 was current. Version 4 is kept." |
| Who deleted a file | "Deleted Mon 12:00." |
| Which teams can read my Drive, by name | The sentence without names |
| How many files a Drive holds beyond the first 1,000 | The sentence about the first 1,000 |
| Renaming or moving a file with its history | Not offered. Writing it under a new name starts a new history. |
| What changed between two versions | Not drawn. The client can read both texts when it is wanted. |
| Pictures, PDFs and pages shown in place; comments on a passage; share links | Download (DRV-3 is P1, DRV-2 is P2) |

### 17.8 People and access as the platform and the web client have them

Sign in, first-run setup, the invitation page and Members are built; the drawing follows them. Who sees a private project or team has operations on the platform and no screen yet. None of the rows below changes what the platform does. Nobody has judged them.

| # | Open | The design shows | Where it shows | Status |
| - | - | - | - | - |
| 89 | Whether making a project or a team private asks first. | Yes: it names the members who stop seeing it and lets the person give access in the same step. Opening it again asks nothing. | Who can see it | Assumed |
| 90 | What happens to the list when a private one is opened again. | It is kept for when it is private again, and the block says so. | Who can see it | Assumed. The platform keeps the grants. |
| 91 | Whether a member who sees a private project or team may read who else does. | Yes, without controls. | Who can see it, as a member | As built: reading the list is allowed to anyone who sees it. |
| 92 | Whether the member responsible for a private team sees it without access. | No: they are ticked in the question, with the reason. | Make it private | As built: the rule that decides who sees a team counts an owner, an admin, a visible team in a visible project, or a grant, and never who is responsible for it. |
| 93 | What a link to something private shows. | One page for missing and private alike. | Nothing here | As built: the platform answers both as not found. |
| 94 | Where a new project's visibility is chosen. | In the first step of Add a project, set to everyone. | Add a project | Settled by the owner (2026-12-01): a new project is shared. |
| 95 | Whether a role change asks first. | No. The select applies and a toast says it. | Members | As built |
| 96 | Where signing out lives. | The organization's menu, and More on a phone. | The shell | Assumed. The web client has it on More and in the desktop app. |
| 97 | The button of first-run setup. | "Create workspace", as built. Every other screen says "organization", so "Create the organization" is proposed. | Setup | As built; the wording is open. |

**Shown beyond what the web client shows, from what the platform already returns:**

| The design shows | From |
| - | - |
| **You** on one's own row; the teams a person is responsible for | The session's member; the teams the reader sees, by their responsible member |
| On a pending invitation: who made it, until when it works, "anyone with the link" | `invited_by`, `expires_at`, an empty `email` |
| "Shown only now" under a new link | The token is returned once |
| Until when an invitation works, on its page | `expires_at` of the preview |
| The whole of Who can see it | `visibility` on a project and a team; the access operations; the members |

**Not drawn, because the platform has no operation for it:** removing a member; resetting a password; a member's email in the list of members, so two people of one name cannot be told apart.

### 17.9 Settings, usage and the checklist as the web client has them

Secrets, the GitHub page, model prices, usage by model, the budget form and the checklist are built; the drawing follows them, in their words. None of the rows below changes what the platform does. Nobody has judged them.

| # | Open | The design shows | Where it shows | Status |
| - | - | - | - | - |
| 98 | Where secrets live. | A Secrets section of Settings (mine, then the organization's); a block in a project's Settings; a block at the foot of an issue's Overview. | Settings, a project, an issue | As built, except the issue's: the web client shows it under the issue, and the Overview is the drawing's place for it. |
| 99 | Which secret is used when two have one name. | A project's row says when it is used instead of the organization's. | Secrets | Assumed. It needs nothing: the client lists both scopes. |
| 100 | The list of settings. | Two groups, with Secrets under You and GitHub in the organization's. | Settings | The web client has one list: API keys, GitHub, Hiring policy, Secrets, Security, Team templates, with Members and Notifications on their branches. Appearance is a menu in its header, with the mode and the theme; the drawing keeps the page with the gallery. |
| 101 | The GitHub page. | The App and its installations. | Settings → GitHub | As built. The Test button drawn before is gone: no operation checks a connection, and each installation shows its state. |
| 102 | How usage is broken down. | One table by project with its teams and their budgets, then By model. | Usage | The web client has three flat tables: By team, By project, By model. The nested table needs the same three reads and the budgets. |
| 103 | Where a new budget is made. | A dialog with the four fields. | Usage | The web client has the form on the page, under the budgets. |
| 104 | Raising a budget. | A dialog: what is paused, the new limit, from now on or for this period only. | Usage | The web client asks for the new limit in the budget's row, once a threshold is reached; its button reads "Raise to 60 and resume". "This period only" needs a field on a budget. |
| 105 | The steps of the checklist. | The web client's five: a worker, a harness, a repository, a team, an issue. | The empty instance | As built. Before, the list began with the organization and joined the project and its staffing in one step (section 15, decision 25); a button now opens the page and not the dialog. |
| 106 | Which steps have a button. | Every step that is not done; the next one's is filled. | The empty instance | As built. Before, only the current step had one. |
| 107 | What a member who is not an owner or an admin sees. | One sentence and no list. | The empty instance | As built |
| 108 | Cost while no prices are set. | $0.00, a dash in the cost columns, and the line about reports without a price. | Usage | As built in its words; the dashes are the drawing's: the web client shows $0.00 in each row. |

**Drawn, and not in the web client:**

| The design shows | It needs |
| - | - |
| Credentials: each login and key that paid, with its limit as last seen | What each login and key paid in the period |
| "The usage of 1 run is not known yet." | The runs whose usage has not been reported |
| A team's budget as a bar in its row of the usage table | Nothing more than the budgets |
| "Paused 2 issues" on a budget, and in Raise which issues it stopped and since when | The issues a budget holds; the web client's row says "Paused" |
| The short list for a person invited to an existing organization | Nothing; it is a second list |
| Approvals, Run guards and Rules as pages of Settings | Their pages; the operations exist for gate policies and rules |

### 17.10 The desktop app, adding a worker and More as they are built

The desktop app's own screens, Add worker and More are built; the drawing follows them, in their words. Nobody has judged the rows below. Row 109 is a requirement against the build and is not the design's to settle.

| # | Open | The design shows | Where it shows | Status |
| - | - | - | - | - |
| 109 | What the person confirms when pairing. | The host name, the operating system and the key fingerprint, under "Is this your computer?"; the worker's name, starting as the host name; a tick, without which Confirm pairing is off. | Add worker | Settled by the Captain (2026-12-01): the build gives way to WRK-3. The web client has the first three and neither the name nor the tick yet, so those two are drawn ahead of it. The card in the desktop app, where the person is at the computer, is drawn as built, with neither. |
| 110 | Whose a new worker is. | A paired computer is the member's personal worker; a shared worker comes only from an enrollment token, made by an owner or an admin, on Linux with Docker. | Add worker | As built, and it stays (the Captain, 2026-12-01). The earlier drawing let the person choose, with a pool and the workspaces at once. |
| 111 | What is asked about a shared worker. | An optional pool, on the token. | Add worker | As built. Its name is its host name; nothing asks how many workspaces it runs at once. |
| 112 | The token. | Never shown: copied, with the file to save it in and the command. Once, ten minutes, revocable. | Add worker | As built |
| 113 | The way from a paired computer to its harness. | One line under the fingerprint, with a link to the worker. | Add worker | Assumed. The web client ends at Done; the earlier drawing had **Sign in a harness** as the next step. |
| 114 | Sign-in in the desktop app. | Email and password inside the app. | The desktop app | As built. Section 12 and architecture 12.5 say the system browser. The Captain's decision (2026-12-01): draw what is built and list the difference. |
| 115 | A refused sign-in in the app. | The platform's sentence as it came: "the email or the password is wrong". | The desktop app | As built. The web client has its own sentence for the same refusal, "The email or password is incorrect." |
| 116 | Pairing this computer. | A button on This computer, then a card to confirm with no code to type. | This computer | As built. Section 12 said the app offers it after sign-in. |
| 117 | The tray. | Three lines: the worker's state, Open Gremlet, Quit Gremlet. | The desktop app | As built. The designed tray stays in section 12 and on `/desktop`, marked as not built. |
| 118 | The groups of More. | Workspace, All teams, This device, as built, under the person's name. | More | As built, with three differences: Drive is a row here and the web client has no Drive yet; Notifications and Push notifications link to their settings, where the web client says "Not available yet" on both; the web client's Design system row is not drawn. |

**Drawn, and not in the desktop app:**

| The design shows | It needs |
| - | - |
| The count of open asks on the tray's icon and the top three asks | The inbox in the app's own process |
| The instance and its connection, the workspaces in use and what runs here, in the tray | The worker's load in the app's own process |
| Pause this worker; Keep awake while teams work | Both settings of a worker (WRK-20) |
| The question before Quit while runs work here; the first-time notice that closing is not quitting | The runs on this computer, known to the app |
| Native notifications with actions | The system's notification service in the app |
| `gremlet://` links | A registered link scheme |
| New issue from anywhere | A global shortcut |
| Start at login | A setting of the app |
| A version too far from the instance's is refused | The instance's version on first start |
| A native terminal for sign-in | A terminal in the app; the web client's terminal works there as in a browser |

### 17.11 Moving an issue or a team to another worker, ahead of its build

The move was drawn ahead of its build, from the platform's plan and the decisions taken on it. Its operations exist now, and the web client's screens are being built on them. Where a row says so the drawing has been amended to the operations, and 17.14 lists where the build stands. The rows marked Assumed are the design's own and nobody has judged them.

| # | Open | The design shows | Where it shows | Status |
| - | - | - | - | - |
| 119 | What the move is built on. | The operations `relocation.preflight`, `relocation.start`, `relocation.get`, `relocation.list` and `relocation.cancel`, with their causes, their states and the facts they give for each issue. | All of Move to another worker (6.4) | Amended to the operations: twelve causes, six states of a move, four of an issue in it, four of the source's copy. |
| 120 | Whether the checks that passed are listed. | No. The dialog lists what stands in the way, and says so when nothing does. | The move dialog | Follows the plan: the preflight returns only what blocks. The first drawing listed the harness, its version and the free workspace slots. No cause speaks of slots, because a run on a busy target queues. |
| 121 | What a missing credential does. | The move starts and waits. Whoever manages the target's logins is asked, and the move goes on by itself. Every other cause keeps the button off. | The move dialog; the banner | Settled by the Captain. WRK-12 lists a missing credential among the refusals, and US-22.1 says the move "blocks until" it is there; the requirement's wording has to follow. |
| 122 | How many actions a cause offers. | One, the action the platform names: sign the worker in, or set the organization's key. | Before it can move | Follows the plan. The first drawing offered both side by side. |
| 123 | Which workers can be chosen. | Every worker but the source, and the pools. None is turned off: what a target cannot take comes back from the check as a cause. | Move to | Amended to the operations (row 163). The first drawing turned off a personal worker by a rule worked out in the client, which is not the platform's rule. |
| 124 | When a session cannot continue. | Not said. The plan for an issue says that its session continues or that a new one starts, without a reason, so the row reads "Starts a new session." and the issue's line says only that a new session started and what it starts from. | The issue rows; the issue's system line | Amended to the operations. The earlier drawing gave a reason: an older harness on the target, or a session the provider refused. A reason comes back when the platform gives one. |
| 125 | What a new session starts from. | "the issue, its comments, its deliverables and the lead's last messages". | The move dialog; the issue's system line | Follows the plan: no model writes a summary, so the word "summary" is gone. |
| 126 | When the source's copy goes. | One line for each issue from the state of its copy: none, kept until a date, released, or handed over to a run that went back to the source. A line of its own when newer work may still be on the source. | The move, when done | Amended to the operations. The Captain had settled one sentence for the whole move, "at most 7 days"; the 7 days are now the date the platform gives. |
| 127 | What moving one issue leaves behind. | The issue keeps its own worker until it is moved again or given to another team. Its properties and its team's queue say so. | The issue's properties | Settled by the Captain; the wording is assumed. Whether moving it to its team's worker ends that is open with the platform. |
| 128 | A team's move in which one issue did not move. | That issue's row gives the platform's reason, and a banner names the issue. No action is offered. | The move, when done; the banner | Assumed. Where that issue runs next, and how its move is tried again, is open with the platform. |
| 129 | How long a finished move is shown. | A banner only when something was left behind. Otherwise a Last move row in the team's Settings. | The team's page and Settings | Assumed |
| 130 | Cancelling. | One press and no question: until the cut-over a cancelled move changes nothing. After that the button is gone and the dialog says why. | The move's progress; the banner | Assumed |
| 131 | Who may move one issue. | Owners, admins, the responsible member of the issue's team, and the issue's own responsible member, who may move that issue and not its team. | The issue's menu | Decided by the Captain. The platform does not allow the last of them yet (row 165). |
| 132 | A team asking to move its own issue. | Not drawn. It will be an ask card, and only a person's answer moves the issue. | | P1 (WRK-12) |

**Drawn, and needing a field the plan does not name:**

| The design shows | It needs |
| - | - |
| While the move waits | Nothing any more: the move's own sentence and a link to the issue that carries the ask, and no name (row 161) |
| While it fetches | Nothing any more: the sentence names no repository, "atlas is fetching the project's repositories." |
| "Started by you at 14:06", "since 14:09", the Last move row | Answered: a move carries who asked for it and when it was asked for, cut over and finished; the name comes from the members |
| Why a move failed as a whole | Answered: the move's own sentence, and what the platform's copies lack when a source was away |
| "Moved here by you on 1 Dec" | Who set the issue's own worker and when; the issue has the worker only (row 162) |

### 17.12 Tokens, connected apps and signing in a device, ahead of their build

None of this was built when these rows were written. Personal access tokens are built since. The CLI's sign-in is built on a change that had not landed when 17.15 was written; 17.15 lists the device page against it, and replaces rows 137 and 138 and, for that page, row 135. Connecting an app is built on a change that had not landed when 17.16 was written; 17.16 lists the consent page against it, and replaces rows 135 and 136. The drawing follows the data the platform's plan lists for these screens; the rows marked Assumed are the design's own and nobody has judged them.

| # | Open | The design shows | Where it shows | Status |
| - | - | - | - | - |
| 133 | What these screens are built on. | The proposed operations `api_token.*`, `oauth_authorization.*`, `oauth_request.*`, `device_request.*` and `member.revoke_credentials`, with the data their plan lists for the screens. | All of 6.14 | Ahead of the build. Names and fields may change with it. |
| 134 | Which scopes the consent page lists. | Only the ones the app asked for. One the role lacks is listed, cannot be ticked, and says why. | Connect an app | The platform sends every scope, each marked as asked for or not and as allowed by the role or not, and would accept ones nobody asked for. The design lists only the ones asked for, and that is settled: a grant never holds more than was asked, and never more than the person's role. |
| 135 | Whether an organization is chosen beforehand. | With one organization it is stated. With several, the one the person is in is chosen when it is on the list; otherwise none is. | Connect an app; Sign in the CLI | Settled with the platform: it marks none, and the web client chooses. On the device page the organization is the one the page is in, and each organization is read by itself (row 167). |
| 136 | How an app that registered itself is marked. | A warning in the place of the app's name: it chose its own name, nothing proves who made it, allow it only if you started this yourself. The mark stays on its row in Settings. | Connect an app; Tokens | The words are the design's. The row in Settings needs a field (below). Replaced by row 176: "Not verified." leads, and the name is quoted. |
| 137 | What the device page shows before Approve. | The code again, to compare; when it was asked, as an age and a time; the address it came from; a warning against a code someone else sent. | Sign in the CLI | The facts are the plan's. The warning is the design's. As built since; the time and the address now open the card (row 170). |
| 138 | The CLI's scopes. | "Everything you can do in Gremlet HQ", with Narrow it. | Sign in the CLI | Follows the plan: the CLI asks for every capability the role allows, and the person may narrow them. Replaced by row 168: the list is always open, and only read and issues start ticked. |
| 139 | What a new token starts with. | Neither place ticked, no scope ticked, 30 days. | New token | The places and the 30 days follow the plan. No scope ticked is assumed. |
| 140 | How the new token is shown. | In full, once, with Copy and the sentence that it is the only time. | Copy the token now | Follows the plan. A worker's enrollment token (6.5) is copied and never shown; the two differ, one as built and one as planned. |
| 141 | An expired or a revoked token in the list. | Either stays for seven days, dimmed, says Expired or Revoked and has no button. | Tokens | Settled with the platform: it lists both for seven days, with when and by whom. |
| 142 | Revoking. | It asks once, because it cannot be undone. | Tokens | Assumed |
| 143 | Revoking a person's tokens and connected apps. | **Revoke tokens and connected apps** on the person's row in Members, for owners and admins, and on an owner's row only for an owner. It ends tokens, connected apps and CLI sign-ins, not browser sessions. | Members | Settled with the platform: an admin cannot do it to an owner. An owner may also do it to themselves; that is not drawn, and that is settled too, because Settings → Tokens revokes one's own. Ending a person's access altogether is another action, which nothing describes yet. |
| 144 | Sign in with GitHub. | Not drawn. | | Nothing describes it yet (IAM-1, P1). |
| 145 | An organization's view of everyone's tokens. | Not drawn. Revoke tokens and connected apps is what an owner or admin has. | | Left out of M1 by the plan. |

**Drawn, and needing a field the plan did not name. The platform has since agreed to all three:**

| The design shows | It needs |
| - | - |
| "Not verified" on a connected app's row | The client's kind on `oauth_authorization.list`. Built, with the client's host (row 181). |
| The organization and the scopes on the device page | The organizations with roles, and the scopes with whether the role allows each, on `device_request.lookup`. As built, an answer is for one organization, with the role there and every scope marked; the organizations come from the session (row 167). |
| "Expired" or "Revoked" on a token's row | An expired or revoked token still listed, with when it expired or was revoked and by whom |

### 17.13 The rest of the web client as built: differences, listed and not redrawn

Five places where the web client and this document differ were left for a list. They were read as code, with the markup around every sentence: the issue filters, the team's settings, the roster and the project page in the web client, and the inbox and the notification settings on the branch that brings them, which had not landed when this was written. Each row says which side gives way and what the other needs. "The design takes it" means that the built answer is now the specified one; the prototype still shows the earlier drawing there.

| # | Where | The web client has | The design shows | To match, and which gives way |
| - | - | - | - | - |
| 146 | Issues: the filters | Three selects, Project, Team and Status. Then **Advanced filters**: Assigned member and Responsible member ("Any member", "Current member (me)", "Another member by ID"), Status type ("Open or closed"), Priority, Label as a typed word, "Parent issue key or ID", Unread only and Include archived, with Apply filters and Clear filters. | Chips: the projects, then the chosen project's teams (6.3). | The build's set is the better answer for everything beyond project and team, and the design takes it as it is, under Advanced filters. The chips stay for project and team, because each is one tap on a phone. To match, the build needs chips for those two, and a picker by name where it asks for an ID or a typed label. Built since: project and team are chips, and a member, a label and a parent issue are picked by name. |
| 147 | Team settings: one form | One form, Team settings, saved with Save settings: Team name, Purpose, Disciplines, Team instructions, Harness, Harness version pin, Repository access, Visibility, Run target, Responsible member ID and Reports to. Under it, See it in the tree and Archive. | Stacked blocks in sentences, each acting at once (6.4). | Listed, not redrawn. A form with one Save is a fair first build. The blocks stay the target, because each change there says what it does. |
| 148 | Team settings: where it runs | Run target: "Project default pool", "Worker pool" or "Specific worker", with a typed Pool name or Worker ID. | Where it runs, with Move to another worker (6.4). | The design stands. Once the move exists, changing where a team runs is a move, with its preflight. Until then the field needs a picker of workers and pools by name. Built since: the worker and the pool are picked by name. |
| 149 | Team settings: the responsible member | A typed member ID, with "This member's accounts pay for the team's runs." | The person by name, with "Usage is counted against this person unless an issue has another responsible member." | The build gives way. It needs a picker by name, and its sentence is from before D67: a run uses its worker's credential, and the responsible member's budget and permissions apply. Built since: the member is picked by name, under "Runs use their worker's credentials. This member's budget and permissions apply to the team's runs unless an issue has another responsible member, and they answer the team's asks and approvals by default." |
| 150 | Team settings: visibility | A select, Organization or Private, saved with the form. | Who can see it, which asks before a team becomes private and names who loses it (6.13). | The build needs the question. The select can stay as the control. Read again since: the question can be asked now in a shorter form, and the list to tick waits for the platform (row 190). |
| 151 | Team settings: what the team may do | Under Advanced settings: Capability grants, "One capability per line. To limit its scope, use a colon followed by the scope.", and Additional settings, "A JSON object. Saving replaces all additional settings." | What it may do without asking, as sentences with a choice each. | Listed. To match, the platform has to name its capabilities so that they can be listed and chosen. The JSON object has no drawing and needs none: it stays under Advanced, for an operator. Read again since: the platform names nine groups, and they are drawn as a block of their own (rows 191 to 193 and 195). |
| 152 | Team settings: the harness version | Harness version pin, a typed version; empty means the worker's installed version. | The harness and its version as a fact under Where it runs. | The build is the better answer. The design takes the pin as a field of that block. Not redrawn. |
| 153 | Roster: a subagent's tools | A typed list, "Enter tool names separated by commas or new lines. Leave blank for the harness defaults.", a tick "Allow no tools", and one sentence for the team's harness: "Claude Code supports enforcing native tool limits per subagent."; "Codex CLI only enforces some per-subagent tool limits. It can disable groups of tools, but does not support a per-subagent allowlist for every tool."; "oh-my-pi can restrict built-in tools per subagent. This list does not restrict tools added by MCP servers or extensions." | Checkboxes, with "Not enforced by oh-my-pi" on a row the harness cannot hold, and one notice (6.4). | The three sentences are the better answer, and the design takes them in place of its notice. Checkboxes stay the target. They need the tool names each harness has, and which of them it enforces, from the platform. Read again since: the platform still has no such list (row 194). |
| 154 | Roster: an agent's repository access | Agent repository access, the team's access or less: "An agent can only have the team's access or less." | Repository access for a team (6.10), and nothing for one agent. | The build is ahead. The design takes the field into the roster editor. Not redrawn. |
| 155 | Project: the tabs | Teams · Workspace · Settings, with the project's Default worker pool in the header ("Any worker pool" when none is set). | Teams · Issues · Context · Workspace · Settings. | Built since: the web client has both tabs. This row asked for the project's memory on the Context tab, and that was wrong: memory is a team's. Row 166 lists the tab as built. |
| 156 | Inbox: who settled a card | On a settled card: "Settled by Mira Kovač at 14:05.", "Settled by Core team at 14:05.", "Settled at 14:05." or "Moved to Tomás Herrera at 14:05, who answers it now.", then "It no longer needs you." | "Settled at 14:09. It no longer needs you.", the fallback of 17.6, from when a card did not say who settled it. | The build has it now: a card carries who settled it, or whom it moved to. The design takes the four sentences, and the fallback in 17.6 is no longer needed. Not redrawn. |
| 157 | Inbox: a card's title | Worded in the reader's language from the card's parts: "Answer: …", "Provide a secret: …", "Do a step: …", "Approve or deny: …", "Review: …", "Approved: …", "Changes requested: …", "Mentioned: …", "A run failed: …", "A run needs you: …", "A worker refused to start the run: …", "Budget of Core team at 80% of its weekly run-time limit", "Raise the budget of Core team: its weekly run-time limit is used up", and four for a held issue. A card from before cards had parts keeps the English title it was sent with. | A line that names who asks and what for, "Core team asks to merge", then the subject (6.2). | The build is past the fallback of 17.6: titles are in the person's language. Who asks is still missing from the title, and only from the title: every card already carries the team that raised it, empty when a person or the platform did. To match, the web client words the title with that team. Until it does, the build's titles stand. Built since: a title leads with the team that raised the card, "Core team · Approve or deny: …". |
| 158 | Inbox: loading and failing | "Could not load the inbox. What needs you is still waiting on each issue." with Try again; "Could not mark them as read. Try again."; "Could not change the read mark. Try again." | "Could not load the inbox", then that the instance did not answer and that answers are not lost. | The build's sentence is the better one, because it says where the work still is. The design takes all three. |
| 159 | Notification settings: the words of each state | "Checking this browser…"; "Off. What needs you waits in the inbox."; "On since 28 Nov."; on a page opened over http, "Push needs a secure address. This page was opened over http, and browsers offer push only over https: open gremlet.example.org over https to turn it on."; for a device "Added 28 Nov" and "No push has reached it yet"; "Loading your devices…", "Could not load your devices.", "Loading your push rules…", "Could not load your push rules.", "Could not save that change; the switch is back as it was. Try again." | The same states in the design's own words, and no state for a page opened over http (section 8). | Where the two differ, the build's words stand, and the design takes the state for http. Not redrawn. |

Where only words differ and nothing else does, the build's words stand: the hints under the fields of the team's settings and of the roster, the sentence before a team or a subagent is archived, the rows of More that lead to the notification settings, and "Nothing needs you. The gremlins have it." on an empty inbox.

Rows 146 to 159 have been judged and stand as listed. Each one that takes the build's answer changes the specification and not the product. Of the rows that asked something of the build, 146, 148, 149, 155 and 157 are built since, and each says so. 150 comes with the screens for access, and 151 and 153 come after M1. The three were read again when 17.17 was written, and its rows 190 to 195 say what each needs now.

### 17.14 The move and the project's Context tab against what is built

The move's screens were drawn ahead of its operations (17.11), and the project's Context tab ahead of the web client's. Both exist now. Section 6.4 was amended where the operations decide: the twelve causes with the platform's sentences, "Starts a new session." with no reason, a line for each issue's copy on the source from the copy's four states, the line for newer work left on the source, "atlas is fetching the project's repositories.", and the Context tab as instructions and rules without memory. The rows below are the rest, in the form of 17.13: what the build has, what the design shows, and which gives way. Rows 160 to 166 have been judged and stand as listed. Rows 160, 164 and 165 wait on the platform.

| # | Where | The build has | The design shows | To match, and which gives way |
| - | - | - | - | - |
| 160 | The move: after it, on each issue | For each issue its state, the reason it did not move, the run the cut-over stopped, and when a run of it first ran on the target. The dialog reads "Restored on atlas at 14:11" or "Did not move: …". Nothing says whether the session continued, so the conversation gets no line and the run's divider no label. | "Run 4 started on atlas, in the same session"; in the conversation "This issue moved from mira-mbp to atlas at 13:58. Rivet continues in the same session.", or the line for a new session; "Run 4 · new session · started by the move · 14:09" on the divider. | The build stands until the platform says, for each issue of a move, whether its session continued, which it will. The lines stay drawn, because D32 asks that the issue says when a session starts new. Waiting on the platform. |
| 161 | The move: while it waits for a credential | The move's own sentence of what it waits for, and the ask as a step by hand on the issue that moves, or on the team's first open issue, which whoever answers that issue's asks gets as a card in the inbox. | The first drawing named a person and a time: "Tomás Herrera was asked at 14:06." | The build stands, and the drawing changed with it. An ask moves between people, so a name and a time in the dialog would go stale. The dialog and the banner show the move's sentence and a link to the issue that carries the ask, and no name. |
| 162 | An issue moved by itself | The issue's own worker and nothing more. Who moved it and when is in the newest move of that issue. | Under Worker, "Moved here by you on 1 Dec.", then that it stays there until it is moved again or given to another team. | The design stands. The web client takes who and when from the issue's moves when that list is already loaded, and needs no new field. |
| 163 | Move to: a computer that cannot take the work | Every worker and pool can be chosen. Choosing one runs the check, and the cause says why not: "The target is another member's personal worker; only its owner, or an owner or admin, moves work there." | The first drawing listed such a computer turned off, with "takes only the runs you are responsible for". | The build stands, and the drawing changed with it: no option is turned off. The first drawing worked the reason out in the client, from the worker's owner and the team's responsible member, and that is not the platform's rule: an owner or an admin may move work to another member's computer. |
| 164 | The causes: the words of a sentence | The platform's sentence as it comes. It says "the target" and "the issue" and names neither; for a move already under way it carries the move's identifier and the name of an operation; and who can clear a missing credential comes as one sentence for every kind of worker. | Sentences that name the worker, the harness and the issue, **Show the move** on a move already under way, and "Owners and admins can clear it." | A fault of the platform's wording and not of the web client, which must not reword the platform: 6.4 quotes the sentences as they are built. Waiting on the platform: sentences that name the worker and the issue, a move under way as a field and not an identifier in the sentence, no operation's name in a sentence, and who can clear a cause stated for this target. |
| 165 | Who may start a move | Not stated by the operations. The web client offers the action to owners, admins and the team's responsible member, and shows the platform's refusal if it says no. | Those three for a team. For one issue also the issue's own responsible member, who may move that issue and not its team (row 131). Everyone else reads who can. | Decided, and not built: the platform does not let an issue's responsible member move the issue yet. Waiting on the platform. |
| 166 | Project: the Context tab | **Instructions**, with Edit instructions, "Instructions, in Markdown", Save instructions and "The project has no instructions yet."; **Project rules**, with New rule, "The project owns no rules yet." and, for a member, "Only owners and admins can change the project's rules."; then "Memory belongs to a team: open a team to read what it remembers." | Before this amendment: the rules only, then each team with how many of them reach it. Row 155 asked for the project's memory here. | The design takes the build's tab: instructions, rules, and the sentence about memory, which is a team's. Two things are left for the build. The project's teams under that sentence, each with a link to its Context, are a follow-up for the web client. Propose a rule, in a project with a repository, comes with the rules kept in a repository (CTX-10). |

### 17.15 Signing in the CLI against what is built

The device page was drawn ahead of its operations (17.12). They exist now, on a change that had not landed when this was written: `device_request.lookup`, `device_request.approve` and `device_request.deny`, each for a signed-in session only. Section 6.14 was amended where they decide: one organization for each read of a code, the scopes ticked one by one, with only read and issues ticked from the start, and where the sign-in came from at the top of the card. The rows below are in the form of 17.13: what the build has, what the design shows, and which gives way. Rows 167, 168 and 170 are what was asked of the drawing after the operations were read. Rows 167 to 174 have been judged and stand as listed. Row 169 waits on the platform.

| # | Where | The build has | The design shows | To match, and which gives way |
| - | - | - | - | - |
| 167 | Sign in the CLI: the organization | One read of a code answers for one organization, the one the call is made in, with its name and the person's role there. The person's organizations, each with the role in it, are the session's. Approving names the organization the read showed, and is refused when the call is made in another: "the sign-in was shown for another organization: look the code up again in the organization to approve it in". | Before this amendment: one answer that listed every organization with its role, and a choice among them (17.12). | The build stands, and the drawing changed with it. The list is the session's, the page starts in the organization it is in, and choosing another reads the code again there. The scopes on the page are always those of the organization on the page, and the CLI is signed in to that one. Row 135 now holds for Connect an app only. |
| 168 | Sign in the CLI: what is ticked | Every scope, each marked as asked for or not, as allowed by the role or not, and as elevated or not. Approving grants exactly the scopes it names: none by default, and none because the CLI asked for it. It refuses a scope the role lacks, and an empty list. | Before this amendment: "Everything you can do in Gremlet HQ", with Narrow it, which opened the list with every scope ticked. | The build stands, and the drawing changed with it. The list is always open. Of what the CLI asked for, only read and issues start ticked. Every other scope waits for the person's tick, even when the role holds it and it is not elevated, because a device sign-in can come from someone else's terminal; an elevated one also carries its warning. Row 138 is replaced. The words of that warning, and the second warning that names the elevated scopes ticked, are the design's, after the sentences the web client has for a new token (row 171). |
| 169 | Sign in the CLI: a scope the CLI did not ask for | It would grant one, when the role holds it. | Only the scopes the CLI asked for. | The design stands, by the rule of row 134: a grant never holds more than was asked. The page never names such a scope. Agreed with the platform: approving will refuse a scope the client did not ask for. Waiting on the platform. |
| 170 | Sign in the CLI: where the sign-in came from | The client, when it asked, the address it asked from, and when the code stops working. | Before this amendment: four facts of one weight, the time and the address third and fourth, and a warning under them. | The drawing changed. The age, the time and the address open the card, inside the warning, because a link can carry a code that someone else started. "It works until 14:14." is new, from the build. Whether that address is the one this browser has is not drawn, and no field is asked for it. |
| 171 | The scopes themselves, on all three screens | Nine, by the platform's names, each with its sentence: read, issues, workers, projects.manage, teams.manage, accounts.manage, budgets.manage, usage.read and staffing. Only owners and admins hold projects.manage and budgets.manage. Three are elevated: workers, teams.manage and staffing. Settings → Tokens in the web client lists them so. It lists a scope the role lacks turned off, says "Elevated: only for a token you would trust with this." and, before it makes a token with an elevated scope, asks "Make a token that can change what teams may do?", with "It will hold these elevated scopes, which change what teams may do or where they run: workers. Anything that holds the token can use them as you.", Back and Make the token. | Before this amendment: eleven, under names of the design's own (Read, Issues, Pull requests and so on). The platform has no scope for pull requests or for secrets, and a member's role holds all but two of its nine, where the drawing gave a member four. | The build stands. The design takes the platform's table on all three screens, the names and the sentences as they come, and the prototype is drawn with it. The question before a token with an elevated scope is taken too, and not redrawn. |
| 172 | Sign in the CLI: wrong codes | Reading, approving and denying give one answer, not found, for a code that is unknown, that ran out, or that was already answered. Five such answers in ten minutes, counted for the member, stop every read of a code for the rest of the ten minutes, a right code included, and approving and denying with it. | "Too many wrong codes. Wait 10 minutes and try again." | Stands as built, in the design's words: the one answer stays, and so does the count. The sentence for a wrong code now ends "A code lasts 10 minutes and works once. If yours ran out, run the command again for a new one.", because a code that ran out gets the same answer as a wrong one. |
| 173 | Sign in the CLI: a code that ran out or was answered | The same one answer. Nothing says which of the two happened. | Before this amendment: two pages, "This code expired" and "This code was already answered". | The build stands, and the drawing changed with it. One state, "This code no longer works", says both and sends the person back to the terminal to start the sign-in again. The page shows it when approving or denying finds no sign-in, and by itself at the time the code stops working, which the read gave it. |
| 174 | Connect an app: an elevated scope | Not built. | Before this amendment: the scopes an app asked for all ticked, the elevated ones too. | Decided: an elevated scope an app asked for is not ticked, carries "Elevated: only for an app you would trust with this.", and is allowed only when the person ticks it; the warning that names the ticked ones stands under the list. The other scopes the app asked for and the role holds stay ticked there. The device page is stricter (row 168), because a device sign-in can come from someone else's terminal. Section 6.14 and the prototype are drawn so. Changed since: the consent page takes the device page's rule (row 213). |

### 17.16 Connecting an app against what is built

The consent page was drawn ahead of its operations (17.12). They exist now, on a change that had not landed when this was written: `oauth_request.get`, `oauth_request.approve` and `oauth_request.deny`, each for a signed-in session only, behind an address that starts a request and sends the person to the page. Anyone can register an app there under any name with any https address to return to. Section 6.14 was amended where that decides: the host the person is sent to as the largest line, the name only quoted, "Not verified" on an app that registered itself whatever it is called, and two pages for an app that cannot be trusted. The rows are in the form of 17.13. Rows 175, 176 and 178 are what was asked of the drawing after the operations were read; row 174 had already left the elevated scopes unticked. Rows 175 to 182 have been judged and stand as listed.

| # | Where | The build has | The design shows | To match, and which gives way |
| - | - | - | - | - |
| 175 | Connect an app: where the answer goes | The address the person is sent back to, in full. The client's own host is another field: for an app published at an address it is the host of that address, and for one that registered itself the host of the address it returns to. | Before this amendment: the app's name in the title, and "After you answer, you go back to quill.example.com." as a muted line under who asks. | The drawing changed. The host of the address the person is sent back to is the largest line on the page, and the title and the sentences no longer carry the app's name. The page takes that host from the return address and not from the client's host, because a published app may return to another host; when it does, the page says so. |
| 176 | Connect an app: who asks | How the platform knows the client: built in, published at an address, or registered by itself, where nothing checked who made it. Either kind of app chose its own name, up to a hundred characters. | Before this amendment: the name in bold at the head of the line or of the warning, "Quill · not verified." | The drawing changed. An app that registered itself is marked "Not verified." before anything else, whatever it is called, and the name is quoted, "It calls itself “Quill”.", for a published app as well, because what is verified there is the host and not the name. Changed since: the line for a published app says Published at, not Verified (row 214). |
| 177 | Connect an app: the organization | As for the CLI (row 167): one read of a request answers for one organization, the one the call is made in; allowing names it, and is refused when the call is made in another, "the request was shown for another organization: show it again in the organization to approve it in". | Row 135: a list with the organization chosen beforehand. | The build stands, and the drawing changed with it, as on the device page: the list is the session's, and choosing another organization reads the request again there. Row 135 is replaced. |
| 178 | Connect an app: an app that cannot be trusted | The address that starts a request sends the person to the page with `error=unknown_client`, for a client it cannot find or whose published document it cannot read or accept, or `error=redirect_mismatch`, for a return address the client did not register. The address also carries a description of the error, the client's identifier, and for a mismatch the host that was asked for. It never sends the person back to the client. | Before this amendment: one state, "Gremlet could not check this app", that named both causes. | The drawing changed: two pages, each with fixed words. Nothing the address carries is shown, because anyone can write that address, except the host that was asked for, when it is a host name, as text. No link and no button leads to the app. |
| 179 | Connect an app: Deny goes to the app as well | Denying answers with the address to send the person to, the client's return address with a refusal. | "Either sends the person back." | As built, and as the protocol asks. The design adds one line under the buttons, "Either answer sends you to quill.example.com. To go nowhere, close this page.", because Deny is not a way to stay away from a host one does not trust. Assumed. |
| 180 | Connect an app: when and from where the request came | When it was made, the address it came from, and when it stops waiting. | Not shown. | Not drawn: a request starts in the person's own browser, so the address is their own. The time it stops waiting turns an open page to "This request is no longer valid". |
| 181 | Tokens: a connected app's row | The client's kind and host for each connected app. | The name, with "Not verified" beside an app that registered itself. | The design takes the host onto the row, beside the name, and "part of Gremlet" for the CLI. A name alone says as little there as on the consent page. |
| 182 | Connect an app: what can be allowed | Only a scope the client asked for and the role holds, and only the ones the approval names. | The same (rows 134 and 174). | They match. Nothing is needed. |
| 213 | Connect an app: what starts ticked | A client that names no scope asks for every scope, and an approval grants each one it names that the role holds. | Row 174: the scopes the role holds ticked, the elevated ones not. | Decided: the consent page takes the device page's rule (row 168). Only read and issues start ticked, when the app asked for them. Every other scope waits for the person's tick, even when the role holds it, and the elevated three keep their sentence and their warning. With ticks by role, an owner or admin who allowed such a request would hand over the scopes of their role. Section 6.14 and the prototype are drawn so. |
| 214 | Connect an app: an app published at an address | The client's kind, and the host it is published at. | "Verified: the app is published at quill.example.com.", beside a mark of success. | Decided: the line says "Published at quill.example.com." and has no mark of success. Verified reassures a person who is being phished, and that an app publishes itself at an address says where it is, not whether to trust it. "Not verified" stays for an app that registered itself. |

### 17.17 The sign-ins list, and three rows of 17.13, against what is built

Settings → Tokens lists personal access tokens in the web client. The list of connected apps and CLI sign-ins under them is not built there yet; its operations are, `oauth_authorization.list` and `oauth_authorization.revoke`. Section 6.14 was amended to them, and rows 183 to 189 say where. Rows 190 to 195 are rows 150, 151 and 153 of 17.13, read again against the platform and the web client as they are now. Rows 183 to 195 have been judged and stand as listed, row 192 as it now reads.

| # | Where | The build has | The design shows | To match, and which gives way |
| - | - | - | - | - |
| 183 | Sign-ins: the organization | The list is of the organization the call is made in. A sign-in in the answer carries no organization. | Before this amendment: the organization on every row. | The design gives way. The organization is named once, above the rows, and someone in several organizations is told that what they approved for another is listed there. Nothing is needed of the platform. |
| 184 | Sign-ins: which are listed | Only the ones that still work, newest first: "Revoked and ended ones are not listed." Fifty to a page unless asked otherwise, with a cursor for the next. | Before: nothing about order or pages. A token that expired or was revoked stays for seven days (row 141). | As built. A revoked sign-in leaves the list at once and a toast confirms it; **Show more** stands under the rows. A sign-in is not kept dimmed the way a token is, and the design does not ask for it. |
| 185 | Sign-ins: the name | The client's name, how the platform knows it, and its host. A client that registered itself chose its own name, up to a hundred characters, and may have chosen the CLI's. A client the instance no longer keeps is answered as registered, under its identifier. | Before: the name in bold with the host beside it (row 181). | The design changes: every name but the built-in client's stands in quotation marks, as on the consent page (row 176). Drawn with a client that calls itself Gremlet CLI, with a long name, and with a client under its identifier. |
| 186 | Sign-ins: telling two apart | When it was approved, when it was last used, to the minute and null until then, and when it ends. Nothing names the terminal or the device a sign-in was made from. | Before: "Signed in 28 Nov · last used today 13:40". | The design shows signing in to the minute, "Not used yet", and the day it ends, and the question before a revoke repeats them. That is all that tells two sign-ins of the CLI apart. A name for the terminal, sent by the CLI when it signs in and shown on the device page and here, would do it better. The platform has no field for one, so it is not drawn. |
| 187 | Sign-ins: where it may be used | Where its tokens may be used: the API or the MCP server. | Not shown. | The design takes it onto the row, in the words the token rows are built with: "MCP clients" and "CLI, REST and the change stream". |
| 188 | Sign-ins: revoke | Revoking by the sign-in's identifier answers whether this call ended it, false "when it had ended before". An identifier that is not the person's in this organization is refused, "you have no sign-in with this id". | Before: "Disconnect Quill?" with **Disconnect**, under a button that says Revoke. | The design says Revoke throughout, as the operation and the built token dialog do, and says which sign-in. One that had ended before says "That sign-in had already ended.", and the refusal is treated the same way: in both cases the list is read again. |
| 189 | Tokens: loading and failing | The token list says "Loading your tokens…" and "Could not load your tokens." with Try again. It is one request; the sign-ins are another. | "Loading…" and "Could not load this list." for both lists at once. | The design takes the build's sentences and gives the sign-ins their own, so that one list can fail while the other shows. |
| 190 | Team settings: visibility (row 150) | The select, as in row 150. Since then the open choice is turned off for a team in a private project. The platform shows a private project or team to owners and admins only, and access cannot be given to anybody else yet. | The question with a list to tick, Give access to (6.13). | The question can be asked now without the list, and 6.13 has that form: who stops seeing the team, from the organization's members whose role is member, and a warning when one of them is responsible for it. The build needs it, and a line beside the choice it turns off. Who has access, Give access and the list to tick wait for access on the platform. |
| 191 | Team settings: which tools a team holds (row 151) | A team is granted groups of the platform's tools. Nine can be granted, `pull_requests`, `projects.manage`, `teams.manage`, `staffing`, `budgets.manage`, `workers.read`, `usage.read`, `routines.manage` and `plugins.propose`, and any other name is refused with the list of them. Every team holds `issues` and `delegation`, and a team with access to its project's repositories holds `pull_requests` without a grant. The web client has one text field, a group to a line. | Not drawn before. | Drawn as a block of the team's settings, a checkbox for each group with what it opens (6.4). The text field gives way to it. The sentences are the design's, after the architecture's table of groups; the platform sends none, and the web client keeps the nine names itself until it does. |
| 192 | Team settings: a grant's scope | A grant can carry a scope of up to 200 characters, and the field's hint says "To limit its scope, use a colon followed by the scope." Nothing on the platform reads a scope: which tools a team gets, and what it is refused, follow the group alone. | No field for one. | Decided: the platform refuses a grant that is written with a scope, and the hint goes. The design offers no field for one, and shows a grant that was stored with a scope as not limited by it: "Stored with a scope, “team:core”. The scope limits nothing: the team holds the whole group." Saving the grants writes it without the scope. |
| 193 | Team settings: groups that open nothing | `routines.manage` and `plugins.propose` can be granted. No operation asks for either yet. | Listed, each with "No tool uses it yet." | As drawn, so that a tick there is not taken for a change. Leaving the two out until they open something would do as well. |
| 194 | Roster: a subagent's tools (row 153) | As in row 153. An agent's tools are a list of up to 200 names; none set means the harness's defaults, and an empty list none. Nothing lists the tools a harness has, or which of them it enforces. | Checkboxes (6.4). | The build stands as the specified control. The checkboxes wait for one thing from the platform: a list of each harness's tools that says which it enforces. |
| 195 | Team settings: what a team may do without asking | Nothing of it in the team's settings. | Three rows, Free or Asks first (6.4). | Row 151 set this block against the capability grants, and they are two things. This block is about what asks a person first, and stays as drawn, unbuilt. The grants are row 191. |

### 17.18 People: deactivating, a reset-password link and email, ahead of their build

None of this is built. Section 6.13 draws it from the platform's plan for these operations and from the decisions already taken on it. The rows have been judged: the ones marked Assumed stand as drawn, and rows 200, 201 and 205 were decided afterwards and read as decided.

| # | Open | The design shows | Where it shows | Status |
| - | - | - | - | - |
| 196 | What these screens are built on. | The planned operations `member.deactivate`, `member.reactivate` and `member.responsibilities`; `email` and `deactivated_at` on `member.list`; a reset link made by an owner or admin, and the two public addresses behind the page it opens. | Members; Set a new password | Ahead of the build. Names and fields may change with it. |
| 197 | Who deactivates and reactivates whom. | An owner anyone, an admin a member or an admin. Only an owner an owner, never the last owner, nobody themselves. | Members | Decided. |
| 198 | Whether responsibilities are handed over first. | No. They are shown before deactivating and again afterwards, each with a link to where it is changed. Deactivating does not wait for them. | Deactivate | Decided that they are shown so that they can be reassigned. Follows the plan: the operation answers with them. |
| 199 | What an issue of a deactivated person does. | It is held, "Held: no responsible member", until it has another responsible member. | The issue | Decided that it is held with that reason. The words of the status, and that choosing another responsible member is what lifts it, are assumed. |
| 200 | What happens to a run that is going. | It finishes, and its issue is held afterwards. The question before deactivating says so, the run is listed with what the person is responsible for, and the issue says it while the run goes. | Deactivate; the issue | Decided: a run that is in an attempt when its responsible member is deactivated finishes, and the issue is then held. |
| 201 | Whether reactivating lifts those holds. | Yes, where the person is still the responsible member. An issue that was given to someone else stays as it is. The question before reactivating says both. | Reactivate | Decided. |
| 202 | Who deactivated a person. | Not shown. The row says since when. | Members → Deactivated | Follows the plan, whose list carries the time only. By whom is worth a field. |
| 203 | What a member sees. | Nobody who is deactivated, and no email. | Members | Follows the plan: the list leaves deactivated people out unless an owner or admin asks for them, and has the email only for owners and admins. |
| 204 | Where a deactivated person's name still stands. | Wherever they wrote or did something, unchanged. On an issue they are responsible for, with Deactivated beside it. | The issue | Assumed. |
| 205 | Who makes a reset link for an owner. | Only an owner. | Members | Decided: only an owner makes a reset link for an owner, because an admin who made one could sign in as that owner. |
| 206 | Whether someone makes a reset link for themselves. | No. One's own row has no such action. | Members | Assumed. Changing one's own password while signed in is another screen, and is not drawn. |
| 207 | A reset link for a deactivated person. | Not offered. | Members → Deactivated | Assumed. |
| 208 | What the refusal for another organization says. | That the person also belongs to another organization on this instance, which the reader does not manage. It names none. | A reset-password link | Decided that it names none. |
| 209 | What the page behind the link shows of the account. | Nothing: no name and no email. | Set a new password | Assumed, so that a link in the wrong hands tells nothing. |
| 210 | How long a new password must be. | At least 10 characters, as on the invitation page. | Set a new password | Assumed. |
| 211 | Whether setting a password signs the person in. | No. The page ends with Sign in. | Set a new password | Assumed. Whether the account's other sessions end is the platform's to say; the page does not claim it. |
| 212 | The address of the page. | `/password-reset`, with the link's secret after "#" so it reaches no server or proxy log. | A reset-password link | Settled: the platform's two public addresses are `/v1/password-reset/lookup` and `/v1/password-reset`, and the link names the page. |

### 17.19 The unit's acceptance rows: what was drawn for them (drawn, not yet judged, 2026-12-02)

| # | Question | Decision | Where it shows | Status |
| - | - | - | - | - |
| 215 | What an issue routing cannot place says, and what its one action is. | "GRM-147 will not start…" with **Assign**; setting the intake is offered for the next issue, not as the fix for this one, because routing does not run again on a settings change. | 6.11, the issue's status line, New issue, lists | Settled. The build shows the platform's sentence as text and no action; the design's words may be used or the build's, with the button. |
| 216 | Where a team's finished runs are read, and what a row holds. | A fourth section of the Queue tab, one row per ended run with its outcome, its issue, its note and when it ended; the note also stands under the run's header on the issue. | The team's Queue tab, 6.1 | Assumed. The built queue has no ended runs, and the design had no note. |
| 217 | What a row of finished runs shows when the platform gives no note, no title or no ended time. | What it has, and nothing invented: the platform's detail where the note would be, the key alone without a title, no second line without either. | Finished runs | Assumed. |
| 218 | What the team header says about usage and the credential. | Two chips: usage from the team's budget, or what it used when it has none of its own; the credential in the worker page's words, with its limit state where a read gives it and its name alone where none does. Guessing a state is worse than saying nothing. | 6.4, on every tab | Settled. No read was found on master that gives a running team the limit state of the credential it would use next; that read is a follow-up of its own. |
| 219 | That the design's words for the unrouted statement differ from the build's. | The build's sentence with an **Assign** button passes the row; the words may follow either. Listed, not redrawn silently. | 6.11 | Settled by the row's "one sentence, one action". |
| 220 | What the chart shows of a managing team's hiring limits. | One line per managing team: "1 of 3 on demand · 2 of 5 hires this week · 1 of 3 levels deep", each part in the warning colour at its maximum, from the policy's counts. | The chart | Assumed. |
| 221 | Where the worker's install command sits, and which version it names. | On step 1 while it is the next step, naming the instance's own version and address, with **Copy**; **Open Workers** stays the button. | 6.9 | Assumed. |
| 222 | How the acceptance row's "step 1 done" maps to the design's five steps. | The organization is what setup finished; one muted line above the list says "Gremlet HQ is set up.", and the list keeps five steps. | 6.9 | Assumed. |
| 223 | What "cannot be chosen" means for a model the credential no longer offers. | The list holds only what is offered; a stored value it no longer offers is shown, marked, and Save is off. Nothing is swapped for it and no run falls back to another model. | The roster, the issue's model chip, 6.11 | Assumed. |
| 224 | What the sign-ins list says above the rows. | "What you allowed to act as you in Gremlet HQ. Revoke one and it is refused at its next request." with the several-organizations line for someone in more than one. | 6.14 | Settled: the drawing took the built sentence. |
| 225 | The word for ending a sign-in. | **Revoke** on the row, in the confirmation and in the sentence, because the tokens list above it says Revoke and one word for one act is worth more than either drawing's habit. | 6.14, 17.17 row 150 | Settled by the owner's decision through the Captain. |
| 226 | How a template file is hired. | From the hire dialog directly, showing the same preview first, with anything the file did not state as a default; importing it into the library in Settings → Templates is the second way in. | 6.4, hire step 1; import at Settings → Templates | Settled by the owner's decision through the Captain. |
| 227 | Where a team's usage and credential show, now that they are built. | A block under the team header: Worker, the usage chip, and the credential as **Last placed run** with the title saying the next run's limit is not readable here. | 6.4 | Settled: the drawing followed the build. |
| 228 | The words of the compaction event and of the project dialog's no-repository state. | "The conversation was compacted automatically", with "182,000 → 41,000 tokens"; and a project with no repository is the state of leaving both fields empty, not a third choice. | 6.1, 6.4 | Settled: the drawing followed the build. |

