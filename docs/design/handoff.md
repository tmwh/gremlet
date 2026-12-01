# Engineers' handoff

What to change in the code to build [ux.md](ux.md). Three parts: tokens for `packages/tokens`, components `packages/ui` lacks, and the order to build the M1 screens in.

Values below are Soot, the default theme. **Gremlet has many themes** ([themes.md](themes.md)), and a person switches between them. Token *names*, components and build order are the same for every theme; a theme supplies the values of section 1.2 and the fonts. Land the names first, then the default theme, then the others (section 1.4).

## 1. Tokens

### 1.1 Names: what changes in `packages/tokens/src/index.ts`

| Change | Tokens | Why |
| - | - | - |
| Remove | `status-open`, `status-active` | Replaced by the status set below, one token per status of ux.md 4.1. |
| Remove | `agent-avatar` | A gremlin avatar carries its own hue; a person's fallback uses `secondary`. |
| Keep, new values | `status-waiting`, `status-done` | |
| Add | `status-working`, `status-needs-you`, `status-review`, `status-failed`, `status-idle` | |
| Add | `faint-foreground` | Third text level: timestamps, counts, placeholders. Still 4.5:1. |
| Add | `link` | Links and issue keys in running text; the accent itself is not readable as text in light. |
| Add | `primary-border` | Edge of a primary button. |
| Add | `inset` | Sunken surface: work blocks, code, the pending strip. |
| Add | `diff-add`, `diff-del` | Diff counts and gutters. Rows use them at 12% opacity. |
| Add | `gremlin-ink`, `gremlin-eye` | The same in every theme and mode; the avatar's pupils and eyes. |
| Add | `shadow-pop` | The one elevation, for popovers, dialogs, toasts. |
| Keep the names | `type-sans`, `type-display`, `type-mono` | New values. The prototype calls them `--font-*`; keep the package's names. In Soot `type-display` equals `type-sans`: there is no serif. Add `type-prose` for messages and documents, which Ledger sets in a serif and Machine room in a sans. |
| Change | `radius` | `0.5rem` in Soot. Every corner in a component is a multiple of `radius` (a quarter of it to one and three quarters), never a fixed number of pixels, so that a theme with square corners is square everywhere. |
| Add | `label-case`, `label-tracking` | The case and letter spacing of section labels (sidebar headings, pane sections, list groups, the head of an ask card). `none` and `0` in Soot; capitals in Ledger, Machine room and Blueprint. |

Each new colour needs its line in the `@theme inline` block of `packages/ui/src/styles/globals.css` (`--color-status-working: var(--status-working)` and so on) so that Tailwind utilities exist for it. The generator and its test need no structural change.

### 1.2 Values (Soot, the default theme)

| Token | Light | Dark |
| - | - | - |
| `background` | `#f3f3ef` | `#0f100e` |
| `foreground`, `card-foreground`, `popover-foreground`, `secondary-foreground`, `accent-foreground`, `sidebar-foreground`, `sidebar-accent-foreground` | `#181a16` | `#ecede8` |
| `card` | `#ffffff` | `#161815` |
| `popover` | `#ffffff` | `#1d1f1b` |
| `primary`, `sidebar-primary` | `#c6f04a` | `#c6f04a` |
| `primary-foreground`, `sidebar-primary-foreground` | `#161b06` | `#161b06` |
| `secondary` | `#ebebe6` | `#242622` |
| `muted` | `#f0f0eb` | `#1e201c` |
| `muted-foreground` | `#565a52` | `#a6a9a1` |
| `accent` | `#ecefe1` | `#262a1e` |
| `destructive` | `#b83227` | `#ff7b6e` |
| `border`, `sidebar-border` | `#e0e0da` | `#2a2d27` |
| `input` | `#7f837a` | `#6c7067` |
| `ring`, `sidebar-ring` | `#4f6b00` | `#c6f04a` |
| `sidebar` | `#f3f3ef` | `#0f100e` |
| `sidebar-accent` | `#e5e6de` | `#1f211d` |
| `chart-1` to `chart-5` | `#4f6b00` `#3f5f8a` `#6447b5` `#9a5200` `#1c7550` | `#c6f04a` `#8fb0d9` `#b7a1f5` `#f5b84c` `#63cfa0` |
| `faint-foreground`, `status-idle` | `#6a6e66` | `#868980` |
| `link` | `#4f6b00` | `#cdf25f` |
| `primary-border` | `#a5cc2e` | `#c6f04a` |
| `inset` | `#f7f7f4` | `#121411` |
| `status-working` | `#4f6b00` | `#c6f04a` |
| `status-needs-you` | `#9a5200` | `#f5b84c` |
| `status-waiting` | `#3f5f8a` | `#8fb0d9` |
| `status-review` | `#6447b5` | `#b7a1f5` |
| `status-done`, `diff-add` | `#1c7550` | `#63cfa0` |
| `status-failed`, `diff-del` | `#b83227` | `#ff7b6e` |
| `gremlin-ink` / `gremlin-eye` | `#141610` / `#ffffff` | the same |
| `shadow-pop` | `0 1px 2px rgb(0 0 0 / .06), 0 8px 24px rgb(0 0 0 / .1)` | `0 0 0 1px rgb(255 255 255 / .06), 0 12px 32px rgb(0 0 0 / .5)` |
| `type-sans`, `type-display` | `"Inter Variable", Inter, ui-sans-serif, system-ui, sans-serif` | the same |
| `type-mono` | `"JetBrains Mono", ui-monospace, "SF Mono", Menlo, Consolas, monospace` | the same |

The source of these values is [prototype/src/tokens.css](prototype/src/tokens.css).

**Fonts.** Inter Variable and JetBrains Mono, both under the SIL Open Font License, bundled with the web build (the app must work on a LAN with no internet, and the desktop app loads from its own bundle). The prototype falls back to system fonts so that it stays one small file.

**Type scale.** 14 px base on desktop (15 px on a phone), line height 1.5 in prose and 1.35 in rows. Sizes in use: 11.5, 12, 12.5, 13, 14, 17 (phone titles), 20 and 22 (page titles). Weights 400, 500, 600. Numbers that change or align use tabular figures. Mono at 12 to 12.5 px for keys, paths, commands and durations.

**Space and size.** A 4 px grid. Rows are 32 px high on desktop and at least 44 px on a phone; headers 44 px (52 px on a phone); the sidebar 248 px; the context pane 400 px; the conversation column 780 px at most; pages 920 px at most. Breakpoints: 760 px (phone layout) and 1024 px (the sidebar is fixed from here up).

### 1.3 Measured contrast (Soot)

Computed from the values above with the WCAG 2.1 formula.

| Pair | Light | Dark | Needs |
| - | - | - | - |
| `foreground` on `background` / `card` | 15.8 / 17.5 | 16.2 / 15.2 | 4.5 |
| `muted-foreground` on `background` / `card` / `secondary` | 6.3 / 7.1 / 5.9 | 8.0 / 7.5 / 6.4 | 4.5 |
| `faint-foreground` on `background` / `card` | 4.7 / 5.2 | 5.4 / 5.0 | 4.5 |
| `primary-foreground` on `primary` | 13.4 | 13.4 | 4.5 |
| `link` on `background` / `card` | 5.5 / 6.1 | 15.0 / 14.0 | 4.5 |
| `destructive` on `background` / `card` | 5.4 / 6.0 | 7.6 / 7.1 | 4.5 |
| Lowest `status-*` on `background` (idle) | 4.7 | 5.4 | 3 as an icon, 4.5 as text |
| `ring` on `background` / `card` | 5.5 / 6.1 | 14.5 / 13.6 | 3 |
| `input` (field border) on `background` / `card` | 3.5 / 3.9 | 3.8 / 3.5 | 3 |
| `primary` (button fill) on `background` / `card` | 1.2 / 1.3 | 14.5 / 13.6 | see below |

In light mode the primary fill does not reach 3:1 against the page, in Soot and in four other themes with a pale accent. The button is identified by its label, which is enough for the criterion as written, but give `Button variant="default"` a 1 px border in `ring` in light mode. The same applies to an "on" switch: its state must be carried by the knob position, and the knob uses `primary-foreground`.

### 1.4 Themes

The twelve built-in themes and the rule that completes a theme from a few colours are in [themes.mjs](themes.mjs), which the prototype's build reads. Port it rather than copying values out of the prototype.

| Part | What to build |
| - | - |
| `packages/tokens` | A `themes` list beside the default. Each entry has an id, a name, one sentence, its colours for light and dark (either every token, or the few chosen ones that `derive` completes), and its radius, fonts and label case where they differ from the default. |
| The generator | Keeps the default under `:root` and `.dark`. For every other theme it emits `[data-theme="<id>"]` and `[data-theme="<id>"].dark` (and `.dark [data-theme="<id>"]`, for previews). A block sets every token, so a theme never inherits from the one under it, and any element can show a theme by carrying `data-theme`. |
| The generator's test | The contrast table of [themes.md](themes.md) for every theme in both modes (`checkThemes` in themes.mjs is the reference). A theme that fails does not build. |
| `gremlet/theme-provider` | Puts `data-theme` on the root element beside the `light` or `dark` class, from the choice kept on the device, and applies it in the same inline script that already prevents a flash of the wrong mode. An unknown id falls back to the default. |
| Fonts | Inter Variable and JetBrains Mono are bundled and cover ten themes. Ledger needs a serif with a licence to embed and a humanist sans; load a theme's own fonts when it is selected, and fall back to the system serif until they arrive. |
| Outside the page | The browser's `theme-color`, the installed app's splash colour and the desktop window's title bar follow `background` of the current theme and mode. |
| Components | Nothing per theme. A component that needs a different look in one theme is a missing token. |

The shadcn/ui components need no change: they already read these variables.

## 2. Components

`packages/ui` has today: avatar, badge, button, card, dialog, dropdown-menu, input, label, separator, sheet, sidebar, skeleton, sonner, table, tabs, tooltip, and `gremlet/agent-avatar`, `gremlet/theme-provider`.

### 2.1 Library components to add (shadcn/ui)

textarea, select, switch, checkbox, radio-group, toggle-group (segmented control), popover, command (the palette), alert-dialog (wide and destructive confirmations), collapsible (work blocks), progress (meters), scroll-area, and the form field wrapper. Nothing else from the library is needed for M1.

### 2.2 Gremlet components to build (`packages/ui/src/gremlet`)

The prototype column names the function or CSS class that draws the component in [prototype/src](prototype/src), which is the reference for its anatomy and states.

| Component | What it is | Prototype | Notes for the build |
| - | - | - | - |
| `GremlinAvatar` | Square pixel avatar generated from a name; sizes 16 to 64; moods awake and asleep | `gremlin.js` | Port the generator as a pure function returning SVG rects; deterministic from the name, so it needs no storage. `role="img"` with the agent's name. Replaces the icon fallback in `AgentAvatar`. Blink animation only when `working` and motion is allowed. |
| `PersonAvatar`, `TeamAvatar` | Round initials or photo; a team is its lead's gremlin | `personAv`, `teamAv` | |
| `StatusIcon`, `Status` | The seven status glyphs; icon with its word | `icons.js` (`st-*`), `status()` | Custom 16 px glyphs, distinct in shape. The working ring spins; static when motion is reduced. Never render the icon without a text alternative. |
| `StatusLine` | The line above the composer | `.runbar`, `.needbar` | `role="status"`, polite; announce changes of state, not the clock. One action slot. |
| `Composer` | Text area, attach, context chips, split send button with the delivery menu | `Dock()` in `screen-issue.js` | The label of the button comes from the run state and the chosen delivery. Enter sends, Shift+Enter breaks; respect IME composition. Draft is kept per issue. |
| `PendingStrip` | Undelivered messages with Send now, Edit, Cancel | `PendingStrip()` | A list; each row is keyed by the receipt id the API returns. Handle the "too late" answer as information. |
| `Message` | A person's or a team's message, with a receipt line | `personMsg`, `agentMsg` | Streaming text is appended without re-rendering earlier content; the finished message is what a screen reader hears. |
| `WorkBlock`, `StepRow`, `SubagentCard` | Collapsed work; one tool call; a subagent's brief and steps | `.work`, `.step`, `.sub` | A disclosure (`aria-expanded`). Virtualise long step lists; keep the open state per run. |
| `RunDivider`, `SystemLine` | Run header with trigger and outcome; one-sentence events | `.rundiv`, `.notice` | |
| `AskCard` | The one card for every ask kind | `AskCard()`, inbox cards in `screen-inbox.js` | One component, a `kind` prop with the seven kinds of ISS-9, and a `canAnswer` prop that disables it with a reason. Built on `ConfirmButton`. |
| `ConfirmButton` | A button that turns into "Cancel · the action in words" and needs a second press | `state.confirming` | The second state must not sit under the pointer's first click target by accident: it replaces both buttons of the row. Reverts after 8 s or on blur. |
| `ContextPane`, `PropertyList`, `DeliverableCard`, `CheckList`, `RunList` | The issue's right pane and its blocks | `PaneOverview()` and siblings | A `complementary` landmark on desktop; the same content in a `Sheet` on a phone. |
| `DiffView` | Read-only unified diff of one file | `.diff` | Lines carry + and − as text, not only colour. Inline comments come later (RUN-13). |
| `Meter`, `BudgetRow`, `StatTile` | Bar with its figure; a budget line; a number tile | `.meter`, `.tile` | The figure is always rendered as text next to the bar. |
| `ThemeGallery`, `ThemeCard` | The theme picker in Settings: a radio group of cards, each a small picture of the shell | `ThemeCard()` in `screens-admin.js`, `.thm-*` | The picture is ordinary markup inside an element with that theme's `data-theme`, so it needs no images and follows the current mode. `role="radiogroup"`; arrow keys move and apply. Applies at once. |
| `SettingRow`, `FactList` | Label, control, description; label and value pairs in dialogs | `.setrow`, `.facts` | |
| `Banner`, `Callout` | Page-wide state (offline, all paused); in-place notice or warning | `.banner`, `.callout` | Offline and paused banners are `role="status"` and `role="alert"` respectively. |
| `EmptyState`, `ErrorState` | Gremlin, sentence, one action; what failed, retry, request id | `.empty` | |
| `Stepper` | The step trail in multi-step dialogs | `.steps` | `aria-current="step"`. |
| `SignInTerminal` | A terminal restricted to one command | `Dialogs.signin` | xterm.js in the browser; in the desktop app the same component fed by the local pseudo-terminal. Read-only except for what the command asks. |
| `RuleRow`, `RuleEditor`, `SelectorPreview` | A rule with its "why" chips; the editor; the live "who gets this" line | `screens-context.js` | The preview is a pure function of selector and roster; share it with the server's compiler tests if possible. |
| `Chip`, `Kbd` | Small labelled value, optionally a button; a key cap | `.chip`, `kbd()` | |
| `ProjectNavGroup`, `TeamNavRow`, `TabStrip`, `BottomBar` | Sidebar group of a project, foldable, with its team rows inside; sidebar row of a team; open tabs; phone navigation | `Sidebar()`, `TabStrip()`, `BottomBar()` in `app.js` | `BottomBar` respects the safe-area inset. |
| `OrgChart`, `OrgNode`, `BranchFold` | The organization chart: people, then teams in reporting order; a team's node; the control that folds a branch into a count | `Screens.org`, `OrgNode()` in `screens-projects.js`, `.oc-*` | A nested list in the markup (`role="tree"` with `aria-expanded` on a folded branch); the connectors are decoration. Under 760 px the same list is an indented outline. A node is a link to the team. No pan or zoom in M1. |
| `TemplateTree` | What a template hires: the managing team and each kind of team under it with its range | `TemplateTree()` in `screens-teams.js`, `.tt-*` | One component in three places: the hire dialog, Add a project, and the template browser. It renders the resolved tree the server returns, so the preview and the hire cannot differ. |
| `StaffingBlock`, `RangeRow` | A managing team's staffing: mode, a range per kind of team, budget, what hired teams run on, dismissal | `StaffingBlock()` in `screens-teams.js` | The mode is a toggle group. A range row shows how many teams exist now and whether the range is at its top. |
| `OnDemandBanner`, `DismissedRow` | The banner on a team hired on demand, with "Keep this team"; a dismissed team on its project, with "Hire again" | `.banner` in `Screens.team`, `ProjectTeams()` | |
| `IssueRow`, `BoardColumn`, `BoardCard` | Issues list and board | `screens-work.js` | The list is a grid of rows with roving focus for J and K. |

**Icons.** The app already uses lucide-react; the prototype's 16 px, 1.5 px-stroke icons were drawn to match that style, and each maps to the lucide icon of the same meaning. Only the status glyphs and the gremlins are Gremlet's own.

### 2.3 One rule for the data behind the words

Every status sentence in the interface ("Waiting on a limit · resets 16:40", "Paused by Tomás") is composed in the client from a **typed reason and its parameters**, never taken as text from the server. The API should return, for a run, an issue and a team: the status, a reason code (`limit`, `budget`, `worker_offline`, `waiting_on_issues`, `waiting_on_review`, `stopped_by`, ...), its parameters (account, reset time, who, which issues), and when the fact was observed. That is what makes the sentences translatable, consistent between the row, the status line and the notification, and testable.

### 2.4 Projects, teams and templates as the screens assume them

The navigation is a tree, so these facts have to hold in the API (ux.md sections 3.1 and 6.4). The last four follow the owner's decisions on staffing and on the team tree, which the PRD does not carry yet; ux.md section 17 lists what the design assumed, so treat them as the shape the screens need and not as settled.

- A team belongs to exactly one project, set when it is hired. The sidebar, the By project view and the hire dialog all read teams through their project.
- An issue carries its own project, and can be assigned only to a team of that project or to a person. The new-issue dialog offers the project first and then that project's teams.
- A template belongs to the organization and records nothing about a project. Hiring copies it; the team keeps the name of the template it came from, for display only.
- A team has at most one parent team. A team with none reports to its responsible member. A team has a project of its own or works in its parent's, and the API returns the effective project together with whether it is the team's own. The chart needs, per team: status with its reason (2.3), the current issue, the count of other open issues, the roster, the harness.
- A template may be a tree: a root template and children by reference, each with a standing number and a maximum. The server resolves a template into the list of teams it would create; the preview and the hire use that same answer.
- A managing team carries its staffing: a mode (only people hire, proposes, hires inside the ranges), and per range the template, the project, the standing number, the maximum and how many exist now; what hired teams run on; the idle time before dismissal. Changing it is a person's action and is audited.
- A team hired by a managing team gets that team's responsible member. Its runs are paid like any run, by the member responsible for the issue. When the pool is busy the hire goes ahead and the run queues; the hire turns into an ask only when no worker or no signed-in account exists for it.
- A team hired by a managing team records who hired it, for which issue and when, and when it will be dismissed. A dismissed team stays readable with its issues, and can be hired again. A hire request has to be safe to repeat: a retry after a lost answer must not create a second team.
- A hire that passes a range, or any hire in the proposing mode, is an ask of kind Hire whose payload is the resolved creation: why, the range and its count, the template and roster, harness, worker or pool with free slots, who pays (the member responsible for the issue the ask is raised on), the budget and the project budget it sits inside, and the dismissal rule. Approving creates exactly that.

Budgets, approval levels and visibility are read as a chain (organization, project, team), and each screen states the level above in a sentence, so the API should return the effective value together with the level it comes from.

## 3. Build order for M1

Ordered so that each step ends in something a person can use, and so that the path "empty instance to a team that works" is whole as early as possible. The prototype route for each screen is in ux.md section 5.

| # | Build | Ends with | Needs from the platform |
| - | - | - | - |
| 0 | Tokens, fonts, `GremlinAvatar`, `Status`, `Chip`, `Kbd`, `EmptyState`, `ErrorState`; restyle the existing shell to the new sidebar (Organization, then the project tree with team rows in reporting order) and bottom bar | The existing shell in the new look | nothing new |
| 1 | **Issue view, reading**: conversation with streaming, work blocks, run dividers, system lines; context pane Overview | Watching a run live | Issue, run events over the stream (RUN-4, API-2) |
| 2 | **Issue view, writing**: composer, steer and interrupt, pending strip and receipts, status line with Stop and Resume | Steering and stopping a run | Message delivery with receipts (RUN-5), stop (RUN-11) |
| 3 | **New issue** and **Issues list** | Giving work and finding it | Create and assign (ISS-4, ISS-10), list with filters |
| 4 | **Ask card** (approval and choice first) in the conversation, then the **Inbox** with its three tabs, confirm and undo | Deciding from one place | Asks (ISS-9), read state (NTF-1) |
| 5 | **Workers**: list, worker page, **add a worker**, **sign-in terminal** | A paired, signed-in worker with no command line | Pairing (WRK-3), accounts (AGT-4), the restricted terminal (D36) |
| 6 | **Projects and teams**: the Organization page (the chart and the By project view), add a project with its staffing, the project page, the team page with Chat and Queue, **hire** a team or a tree of teams from a template, pause and resume | A project with hired teams that take an issue | Projects (WEB-2), teams that belong to a project and report to a team, organization-level templates including trees (ORG-1, ORG-2), queue (TEAM-7) |
| 7 | **Empty instance** checklist | The whole first-run path, joined up | the steps above |
| 8 | **Roster editor**; **Context**: effective context, rules, rule editor, memory | Seeing and changing what agents are told | Roster (TEAM-3), compiled context (CTX-16), rules, memory |
| 9 | **Usage and budgets**, the limit and budget states of the issue view, the limit and raise asks, **Accounts and limits** in Settings | Limits and budgets that explain themselves | Usage (AGT-9), limits (AGT-10), budgets (GOV-1, GOV-2) |
| 10 | The rest of **Settings**, with the theme gallery and the template browser; **staffing** on a managing team, teams hired on demand and their dismissal, the ask at the limit; **move a team**; pause all | Governance in the interface | Approval gates (GOV-3), the staffing grant with its ranges, hiring and dismissal by a managing team, move (WRK-12), global stop (GOV-9) |
| 11 | Issues **board**; the Session, Changes and Context panes; the remaining ask kinds | The full issue view | Sessions per agent (RUN-10), workspace diff |
| 12 | **Phone pass** on every screen above; install as an app; **web push** | Deciding from a phone | Push subscription (NTF-2) |
| 13 | **Desktop additions**: first start, lend this computer, local worker status, tray, native notifications, quit dialog, deep links | The desktop app as a worker and a client | Architecture 12.5 |
| 14 | Command palette, the full shortcut set, the open-tabs strip | Keyboard-first use | search endpoints |

Steps 1 to 4 can be built against fixtures before the platform side exists; the prototype's data file ([prototype/src/data.js](prototype/src/data.js)) is a ready fixture of one organization with every state in it. Phone layout is not a late step in practice: build each screen at both widths as it is made, and use step 12 for what is left.

## 4. States to cover in tests

Each screen has the same checklist; the prototype's demo bar switches through it.

- Issue view: live run, needs you, stopped, worker offline, waiting on a limit, paused by budget, session re-seeded, failed; with and without pending messages; pane open and closed; phone.
- Lists and pages: loaded, loading, empty, error, the person offline.
- Organization: the chart and the outline; a folded branch; a team with its own project and one that inherits; a team hired on demand; a dismissed team on its project.
- Staffing: each of the three modes; a range with room and a range at its top; the ask at the limit, approved and denied.
- Hiring: one team and a tree, each with the preview matching what is created.
- Asks: each kind; answerable and not; reversible (undo) and irreversible (second press).
- Themes: every built-in theme in light and dark. The generator's test covers the values; look at the issue view with a live run, the inbox, the organization chart and Usage in each. Reduced motion.
