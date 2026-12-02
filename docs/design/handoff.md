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

**Space and size.** A 4 px grid. Rows are 32 px high on desktop and at least 44 px on a phone, where buttons and fields are 44 px, small buttons and chips that act 36 px, and text in a field 16 px; headers 44 px (52 px on a phone); the sidebar 248 px; the context pane 400 px; the conversation column 780 px at most; pages 920 px at most. Breakpoints: 760 px (phone layout) and 1024 px (the sidebar is fixed from here up).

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
| `gremlet/theme-provider` | Puts `data-theme` on the root element beside the `light` or `dark` class, from the member's preference (`member.appearance`, kept on the platform and synced to the member's clients) or, when "A different theme on this device" is on, from the choice kept on that device, and applies it in the same inline script that already prevents a flash of the wrong mode. An unknown id falls back to the default. The last value is cached on the device so the first paint needs no request. Syncing with a device override, and no member-made themes in the first release, are defaults of PRD v1.5 that the owner has not confirmed (CLI-3). |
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
| `AskCard` | The one card for every ask kind | `AskCard()`, inbox cards in `screen-inbox.js` | One component with a `kind` prop: question, approval, secret, manual step, raise a budget, and the bodies of ux.md 4.3. A question renders every option with its `effect` under it, ten at most, and always a free answer. A manual step renders `command` in a copyable block when there is one, and sends `done` with an optional `text`. The server's `can_answer` and `can_decide` disable the card, and `cannot_answer_reason` or `cannot_decide_reason` is the sentence shown; "Take over this issue" appears only when the viewer may update the issue. A harness prompt is an approval whose title is what the agent tried. Built on `ConfirmButton`, which is used for merge, publish, deploy, delete, external message and spend. |
| `ConfirmButton` | A button that turns into "Cancel · the action in words" and needs a second press | `state.confirming` | The second state must not sit under the pointer's first click target by accident: it replaces both buttons of the row. Reverts after 8 s or on blur. |
| `ContextPane`, `PropertyList`, `DeliverableCard`, `CheckList`, `RunList` | The issue's right pane and its blocks | `PaneOverview()` and siblings | A `complementary` landmark on desktop; the same content in a `Sheet` on a phone. |
| `DiffView` | Read-only unified diff of one file | `.diff` | Lines carry + and − as text, not only colour. Inline comments come later (RUN-13). |
| `Meter`, `BudgetRow`, `StatTile` | Bar with its figure; a budget line; a number tile | `.meter`, `.tile` | The figure is always rendered as text next to the bar. |
| `ThemeGallery`, `ThemeCard` | The theme picker in Settings: a radio group of cards, each a small picture of the shell | `ThemeCard()` in `screens-admin.js`, `.thm-*` | The picture is ordinary markup inside an element with that theme's `data-theme`, so it needs no images and follows the current mode. `role="radiogroup"`; arrow keys move and apply. Applies at once. |
| `SettingRow`, `FactList` | Label, control, description; label and value pairs in dialogs | `.setrow`, `.facts` | |
| `Banner`, `Callout` | Page-wide state (offline, all paused); in-place notice or warning | `.banner`, `.callout` | Offline and paused banners are `role="status"` and `role="alert"` respectively. |
| `EmptyState`, `ErrorState` | Gremlin, sentence, one action; what failed, retry, request id | `.empty` | |
| `Stepper` | The step trail in multi-step dialogs | `.steps` | `aria-current="step"`. |
| `SignInDialog`, `SignInTerminal` | Signing a worker in to a harness: the notice with its acknowledgement, then a terminal restricted to one command | `Dialogs.signin` in `screens-logins.js` | xterm.js in the browser; in the desktop app the same component fed by the local pseudo-terminal. Read-only except for what the command asks. For a login already on the machine the dialog is the notice alone and its button is "Use this login". For oh-my-pi the provider is chosen first, from the providers it is signed in to on that worker (the one in use marked) and the ones it can be signed in to; a provider already on the machine needs no terminal. The notice comes from the server with its kind (terms or risk) and version; every notice takes a tick, and a risk notice also takes its typed confirmation. The acknowledgement is recorded. |
| `HarnessLogins`, `LoginRow`, `StopUsingDialog` | A worker's one login per harness with its state, and its actions for whoever manages that worker's logins | `HarnessLogins()`, `loginState()`, `Dialogs["stop-login"]` in `screens-logins.js`, `.setrow.login` | Seven states: signed in, limited until a time, found on the machine and not yet in use, expired, unknown, not used because the organization forbids it, not signed in. Sign in and Use this login are disabled while the worker is offline. An oh-my-pi row names the chosen provider (`WorkerLogin.chosen`) and the others on the machine, with Change provider: a login whose notice was acknowledged is chosen in one call (`worker_login.choose`), any other is acknowledged first. The row also says which teams wait or run on a key because their models are another provider's (`login_provider_mismatch`). On a worker in containers the oh-my-pi row has no actions and says that runs there use the organization's key. The plan name, the share of the limit window with its reset time, and the "At own risk" badge need fields the web client does not read yet. A row without a login says what runs use instead, the organization's key or nothing. The server says whether the viewer manages the logins; everyone else gets the state and who does. |
| `ApiKeySettings`, `ApiKeyDialog`, `RemoveKeyDialog` | The organization's API keys: one per harness, and one per provider for oh-my-pi | `ApiKeysSettings()`, `Dialogs["api-key"]`, `Dialogs["remove-key"]` | A key is write-only: the client shows its tail and never reads it back; the tail and the last limit seen need fields the API does not return yet. A key's provider is fixed by its row and never typed. Removing asks first. Each row says which workers run on it now, and an oh-my-pi row that a run uses it when the team lead's model is that provider's. Owners and admins only. |
| `CredentialList` | The worker logins and organization keys that paid, each with its limit as last seen | `UsageCredentials()` | The same limit figures as the worker's page, with the time they were seen. |
| `IntakeSettings`, `RoutingRuleRow`, `RoutingRuleDialog` | A project's intake team and its ordered routing rules | `IntakeBlock()`, `Dialogs["route-rule"]` in `screens-intake.js`, `.rrow` | A sortable list: dragging reorders, and the handle is a button that moves the rule up, so the order can be changed from the keyboard. A rule is rendered as one sentence from its typed condition. |
| `AssignmentLine` | The system line that says how an issue was assigned, and the same origin under the team's name in the properties | `AssignedLine()`, `AssignedHow()`, `.how` | Composed from a typed origin (a rule, the intake team, a team that sent it back with its reason, a team, a person), as 2.3 asks. |
| `WorkspaceTerminal` | The Terminal tab of the context pane: a live shell in the issue's workspace | `PaneTerminal()`, `mayOpenTerminal()` | The same terminal component as `SignInTerminal`, unrestricted. The tab is rendered only when the server says the viewer may open one. Three states: not opened, open, ended by itself with "Open again". Nothing typed or printed is stored. |
| `CompactionEvent` | A compaction in an agent's full session, its one-line step in the run's work, and the count on the run | `CompactEvent()`, `CompactStep()`, `CompactUsage()`, `.compact` | Renders what the transcript's compaction event carries: sizes before and after, the summary where there is one, and whether the standing context was found and delivered again. A harness that reports none gets the sentence that says so, never a zero. |
| `RuleRow`, `RuleEditor`, `SelectorPreview` | A rule with its "why" chips; the editor; the live "who gets this" line | `screens-context.js` | The preview is a pure function of selector and roster; share it with the server's compiler tests if possible. |
| `Chip`, `Kbd` | Small labelled value, optionally a button; a key cap | `.chip`, `kbd()` | |
| `ProjectNavGroup`, `TeamNavRow`, `TabStrip`, `BottomBar` | Sidebar group of a project, foldable, with its team rows inside; sidebar row of a team; open tabs; phone navigation | `Sidebar()`, `TabStrip()`, `BottomBar()` in `app.js` | `BottomBar` respects the safe-area inset. |
| `OrgChart`, `OrgNode`, `BranchFold` | The organization chart: people, then teams in reporting order; a team's node; the control that folds a branch into a count | `Screens.org`, `OrgNode()` in `screens-projects.js`, `.oc-*` | A nested list in the markup (`role="tree"` with `aria-expanded` on a folded branch); the connectors are decoration. Under 760 px the same list is an indented outline. A node is a link to the team. No pan or zoom in M1. |
| `TemplateTree` | What a template hires: the managing team and each kind of team under it with its range | `TemplateTree()` in `screens-teams.js`, `.tt-*` | One component in three places: the hire dialog, Add a project, and the template browser. It renders the resolved tree the server returns, so the preview and the hire cannot differ. |
| `StaffingBlock`, `RangeRow` | A managing team's staffing: mode, a range per kind of team, budget, what hired teams run on, dismissal | `StaffingBlock()` in `screens-teams.js` | The mode is a toggle group, and it is the team's `mode` in its hiring policy. A range row shows how many teams exist now and whether the range is at its top. A range is a child entry of the template version the team was hired from (`min_standing`, `max_total`): text, a link to the template, and **Hire one** for owners and admins. |
| `OnDemandBanner`, `DismissedRow` | The banner on a team hired on demand, with "Keep this team" and "Dismiss"; a dismissed team on its project, with "Hire again" | `.banner` in `Screens.team`, `ProjectTeams()` | Keep and Dismiss open alert dialogs (2.6). Hire again opens `HireOneDialog`. A member sees no buttons. |
| `PolicyTable` | The hiring policy: a row per limit, a column per scope, and "In force" | `PolicyTable()` in `screens-policy.js`, `.tbl.pol` | One component for the organization, a project and a managing team; a `scope` prop says which column is editable. The server returns, per limit, each scope's value, the value in force with its scope, and the current count. Under 760 px only the scope's own column and In force remain (`.optc`). |
| `BudgetTree`, `StackedBar` | The budget under a managing team: the ceiling, one bar in four parts with a legend, a table of the teams below | `BudgetTree()`, `.sbar`, `.leg` | The bar is `role="img"` with the figures in its label, and the legend repeats them as text. `StackedBar` also draws disk use on a worker. Parts take the chart tokens. |
| `HireRequestCard`, `HireRequestList`, `HireRequestDialog` | A hire request with its state, facts, the limits it counts against, the answer row and its history | `HireCard()`, `HireRequests()`, `Dialogs["hire-request"]`, `.lim` | The card is `AskCard` with a body of its own; it is answerable only in the waiting state and for a person who may answer. Approve is a `ConfirmButton`. The request id makes approval safe to repeat. |
| `CreationPreview` | Everything a hire or an import creates, in seven lists, the last one the defaults Gremlet applies | `CreationPreview()`, `.pv`, `.pv-sec`, `.mini` | One component in the import dialog, the hire review and (as facts) the hire request. It renders the server's resolved answer and adds nothing. An empty list says so in a sentence; it is never hidden. |
| `ImportTemplateDialog` | The preview of a template file, and the refusal of one | `Dialogs.import` | Refusals come as typed problems (two versions, a cycle) with the templates involved, and the client writes the sentence (2.3). |
| `WorkspacePolicy`, `ModePicker`, `OverrideRow`, `ResolvedPolicy` | A project's Workspace tab: the four modes as cards, what is fetched, limits, overrides, and the policy resolved for a team on a worker | `ProjectWorkspace()`, `wsResolve()`, `.mode-grid`, `.pick.mode` | `ModePicker` is a radio group. `ResolvedPolicy` shows the server's resolution with the scope of every value; do not resolve in the client. |
| `WorkerRepositoryBlock` | A repository on a worker: mode, disk against budget, who holds the checkout, readers, a row per issue | `WorkerWs()`, `WorkerRepos()` | The same block on the Workspace tab and on the worker's page. |
| `CheckoutQueueDialog`, `DiskDialog` | Who holds a shared checkout and who is next; what holds the space on a worker and what can be removed | `Dialogs.checkout`, `Dialogs.disk` | Only removable parts have a button, and each says what removing costs. |
| `AccessControl`, `AccessChip`, `RefusedStep` | Repository access in team settings and in the hire dialog; the chip on cards and chart nodes; a step that was refused | `AccessBlock()`, `HireAccessRow()`, `AccessChip()`, `.step.refused` | A toggle group of three. A refused step carries the word "refused" as text, not only colour. |
| `CannotRun` | The statement when a team cannot start an issue, with one action or the name of who can take it | `CantRun()`, `NewIssueSay()`, `.callout.cant` | Props: the typed cause (2.3), whether it needs a person, whether the viewer may clear it. `role="status"`. Used in New issue, on the issue and in the status line with the same sentence. |
| `StuckBelowCard`, `GuardCard` | The cards the platform raises: a cause below an issue, a no-progress hold, a run that needs recovery | `StuckBelow()`, `GuardCard()`, `.chain` | `AskCard` with `kind` values of its own and no "who asks". They close when the cause clears, so the client must drop them on that event and not only on an answer. |
| `EndRunDialog`, `RecoveredWorkCard` | Ending a run without its worker; the work an ended run left, when its worker returns | `Dialogs["end-run"]`, `GuardInStream()` | An `AlertDialog`; the default focus is "Keep waiting". |
| `IssueRow`, `BoardColumn`, `BoardCard` | Issues list and board | `screens-work.js` | The list is a grid of rows with roving focus for J and K. |

**Icons.** The app already uses lucide-react; the prototype's 16 px, 1.5 px-stroke icons were drawn to match that style, and each maps to the lucide icon of the same meaning. Only the status glyphs and the gremlins are Gremlet's own.

### 2.3 One rule for the data behind the words

Every status sentence in the interface ("Waiting on a limit · resets 16:40", "Paused by Tomás") is composed in the client from a **typed reason and its parameters**, never taken as text from the server. The API should return, for a run, an issue and a team: the status, a reason code (`limit`, `budget`, `worker_offline`, `waiting_on_issues`, `waiting_on_review`, `stopped_by`, ...), its parameters (account, reset time, who, which issues), and when the fact was observed. That is what makes the sentences translatable, consistent between the row, the status line and the notification, and testable.

The same holds for why work cannot run (ux.md section 6.11). The API returns one typed cause for an issue that cannot start, with: the code (`team_paused`, `project_paused`, `budget_exhausted`, `accounts_limited`, `no_worker`, `worker_offline`, `not_signed_in`, `checkout_held`, `disk_full`, `triggers_capped`, `no_progress`, `needs_recovery`); its parameters; whether it clears with time, and when; the one action that clears it and whether the viewer may take it; who else may; and, on an issue that only waits on the cause, the issue it comes from and the chain between them. The prototype's `coreCause()` in `screens-guards.js` is that object for one issue, and every screen prints from it. A run whose usage has not been reported returns its usage as unknown, not as zero.

### 2.4 Projects, teams and templates as the screens assume them

The navigation is a tree, so these facts have to hold in the API (ux.md sections 3.1 and 6.4). PRD v1.4 and v1.5 carry them (D58 to D63). ux.md section 17 lists the details the design still had to assume; the rows marked Assumed there are the shape the screens need, not settled behaviour.

- A team belongs to exactly one project, set when it is hired. The sidebar, the By project view and the hire dialog all read teams through their project.
- An issue carries its own project, and can be assigned only to a team of that project or to a person. The new-issue dialog offers the project first and then that project's teams.
- A template belongs to the organization and records nothing about a project. Hiring copies it; the team keeps the name of the template it came from, for display only.
- A team has at most one parent team. A team with none reports to its responsible member. A team has a project of its own or works in its parent's, and the API returns the effective project together with whether it is the team's own. The chart needs, per team: status with its reason (2.3), the current issue, the count of other open issues, the roster, the harness.
- A template may be a tree: a root template and children by reference, each with a standing number and a maximum. The server resolves a template into the list of teams it would create; the preview and the hire use that same answer.
- A managing team carries its staffing: a mode (only people hire, proposes, hires inside the ranges), and per range the template, the project, the standing number, the maximum and how many exist now; what hired teams run on; the idle time before dismissal. Changing it is a person's action and is audited.
- A team hired by a managing team gets that team's responsible member. Its runs are paid like any run, by the member responsible for the issue. When the pool is busy the hire goes ahead and the run queues; the hire turns into an ask only when no worker has a credential for its harness, a login or the organization's key (D67).
- A team hired by a managing team records who hired it, for which issue and when, and when it will be dismissed. A dismissed team stays readable with its issues, and can be hired again. A hire request has to be safe to repeat: a retry after a lost answer must not create a second team.
- Every hire by a managing team is a hire request (ORG-15) with an id, a state (draft, waiting, ready, denied, withdrawn), a revision number, the issue it is for and a history. Its payload is the resolved creation: why; the template and its version; each agent with role, harness, model and effort; the worker or pool with free slots and whether the harness is installed there; the responsible member; who pays (the member responsible for the issue it is raised on); what the team may do; its repository access; the budget it carves and what the managing team has left; the dismissal rule; and every limit it counts against, each with its count, its maximum and whether this hire passes it. Approving creates exactly that, once. A ready request names the team it made, and the team names its request.
- The hiring policy (ORG-13) is read per limit as the organization's value, the project's, the managing team's, the value in force with the scope it comes from, and the current count. A project carries one more fact: whether managing teams may hire into it.
- A team's budget carries what it holds, what it used, what it carved to the teams below and what is left to carve; a managing team says whether its ceiling is the project's budget or its own (ORG-14). The chart reads these per node and summed per branch.
- A template import is two calls: a preview that returns the resolved tree, the templates and versions, agents, placement, grants, limits, secrets and the defaults the platform would apply, or a list of typed problems; and the import itself (ORG-16). The hire review uses the same preview for the chosen project.
- A team carries its repository access per repository (write, read, none), and a roster entry may carry a narrower one, with whether the harness enforces it (TEAM-20).
- A project's workspace policy (WRK-22 to WRK-27) is read as the project's values, the overrides per worker and per team with who set them, and, for a team on a worker, the resolved values with the scope of each. Per worker the API returns the disk used by part against the budget, who holds a shared checkout and who waits, the reader copies with their revisions, and the state of each issue's workspace (in use, kept, parked).

Budgets, approval levels and visibility are read as a chain (organization, project, team), and each screen states the level above in a sentence, so the API should return the effective value together with the level it comes from.

### 2.5 The first release: a blank team, templates, the project's tree and changes

ux.md 6.1 and 6.4 specify these, and inventory rows 44 to 50 list their states and routes. This is what each screen reads and calls, in the product's own names where it has them.

**Changes (rows 49 and 50).**

- The view reads `issue.changes` once: the report (its run, time and worker), the list of the issue's reports for the picker, and per repository the branch, `head_sha` and `pushed_sha`, the commits, and the two lists of files. The mark on a repository is derived: `pushed_sha` null is Not pushed, different from `head_sha` is Not all commits pushed, equal is Pushed; no commits, no mark. `run_id` null with no repository is "No run has finished yet".
- A file's diff is read with `issue.change_diff` when its block is first shown, and parsed in the browser from the text of `git diff`. `too_large`, `binary` and `not_stored` are the three sentences of 6.1; the limits in the sentences come from the answer (`limit_bytes`) and not from the client.
- The diff inside the conversation needs no read: it comes from the tool call's input (`file-changes.ts`), and the Changes view draws its files with the same component (`diff-view.tsx`) plus line numbers and hunk headings. Both wrap long lines; neither scrolls sideways.
- A statement of freshness is part of the data, not decoration: every place that shows a report names its run and time, and says when a later run is going.
- Not in the first release, and therefore not to be built from the older drawing: a pull request in the strip, checks, the change as merged, rendered documents, pictures side by side, folding generated files.

**Templates (rows 27, 35, 45, 46).**

- A template is named by its slug; a version is a number that never changes. The browser reads `template.list` (with archived ones for the Archived list) and `template.get` for the selected version: its node for "In it", its child entries for the tree.
- "Change the tree" and "Save as a template" both end in a new version (`template.publish`) or a new template (`template.create`, or `template.save_team` for a team). Nothing is a draft on the server: unpublished changes live in the page until Publish or Discard.
- Built-in templates (`source: builtin`) refuse publish and archive; the browser offers Save a copy instead.
- Archive and Bring back are `template.archive` and `template.restore`.
- Import is `template.import_preview` and `template.import_apply` with the preview's hash. A refusal because the hash no longer matches is the state "Something changed here since this preview"; `action: skip` on a version is "was already here and was not changed".
- The Versions list reads four fields of a version: `published_by_member_id` and `published_at` for who published it and when, `note` for the line on what changed, and `team_ids` for the teams hired from it.

**The project's tree and a team's place (rows 47, 48).**

- The tree needs nothing new: a team's parent, its agents, its status and current issue, its marks. A team of another project appears only where the line to the top passes through it.
- Changing who a team reports to is `team.move`; archiving is `team.archive`. The dialog's two refusals for archiving (teams report to it; a run is live) and the count of open issues are checked before the press and again by the platform.
- A blank team is `team.create` with the fields of the form. The model field is a list in the drawing. That needs an operation that lists what a harness offers with a credential, which is not in the first release, so the dialog keeps typed text until it exists.

### 2.6 Staffing as the platform has it

ux.md 6.4 specifies these screens, inventory rows 30 to 32 and 51 to 53 list their states and routes, and 17.4 lists what is assumed. This is what each one reads and calls.

| Component | Drawn in | Reads and calls | Notes |
| - | - | - | - |
| `PolicyTable` | `PolicyTable()` in `screens-policy.js` | `hiring_policy.list`, `hiring_policy.effective`, `hiring_policy.set` | Rows: `mode`, `accepts_hires` (the project's switch), `max_on_demand_teams`, `max_depth`, `max_hires_per_period {count, period}`, `max_budget_per_hire {tokens, run_seconds, runs, cost}`, `idle_dismiss_after_seconds`, `approver_member_id`. In force shows the effective value, its scope and `counts`. A refusal with `policy_looser_than_parent` marks the field and names the value above. Owners and admins edit; a member reads text. |
| `HireRequestCard`, `HireRequestList` | `HireCard()` in `screens-policy.js`; `hireFacts()`, `hireNote()`, `hireHistory()` in `screens-staffing.js` | `hire.get`, `hire.list`; the approval of gate `hire`, whose `base` is the preview | The state shown comes from `state` and what hangs on it. `pending` with `approval_id` waits for a person, and `pending` with `ask_id` waits for a worker. `denied` with `refusal.code` `approval_rejected` was denied by a person (the message is the reply), `approval_expired` means nobody answered, and any other code is Refused with the sentence for that code. Then `failed`, `ready` (with `created_team_id` and `revived`), `withdrawn` and `draft`. Facts come from the preview: `instantiation.teams` and their agents, `payer_member_id`, `budgets`, `limits`, `revives_team_id`. The answer row shows only when the approval's `can_decide` is true; otherwise the card says who it waits for. |
| `CapacityAskCard` | `CapacityAsk()` in `screens-staffing.js` | The ask of kind `manual_step` whose prompt starts with `staffing_capacity:` | Answered with the manual step's Done and optional note. Any other manual step keeps its ordinary card. |
| `HireOneDialog` | `Dialogs["hire-one"]` | `hire.draft {team_id, child_key, issue?, budgets}`, then `hire.submit` | A person's submit goes ahead without approval, and the team it makes is a standing team (ORG-10; the platform makes it on demand until that is changed). The request comes back `ready`, or `denied` with a refusal, which the dialog shows with the form kept. `staffing_capacity` is a refusal here, not an ask. |
| `DismissTeamDialog` | `Dialogs["dismiss-team"]` | `team.dismiss` | The refusals `team_busy` and `standing_below` come as conflicts whose message starts with the code. The dialog shows them with the button disabled. |
| `KeepTeamDialog` | `Dialogs["keep-team"]` | `team.keep` | Owners and admins. It is not undone. The refusal for a team above the top of its range follows ORG-10; the platform's part is being built. |

### 2.7 Deliverables, review, documents and pull requests as the platform has them

ux.md 6.1 specifies these screens, inventory rows 54 to 57 list their states and routes, and 17.5 lists what is assumed and what is drawn ahead of the platform. This is what each one reads and calls.

| Component | Drawn in | Reads and calls | Notes |
| - | - | - | - |
| `DeliverableCard`, `DeliverableRow` | `DeliverableCard()`, `DlvPaneRow()` in `screens-deliver.js` | `deliverable.list` for the issue; `deliverable.withdraw` | `kind` is `pull_request`, `branch`, `document` or `link`. `content`, for a branch and a document, is `pending`, `ready`, `not_pushed`, `too_large` or `binary`, and each has its sentence. `state` is `submitted`, `approved`, `changes_requested` or `withdrawn`; `latest_review` gives who decided and the comment. Who submitted it is `submitted_by_agent_id` with `run_id`, or `submitted_by_member_id`. A pull request's line comes from `pull_request {number, url, state, head_sha}` on the deliverable. Do not read a pull request or its checks for the card: a person cannot call those yet, so the counts come from `issue.changes` and the checks are left out (ux.md 17.5). |
| `ReviewForm` | `dlvForm()`, `dlvButtons()` | `deliverable.review {id, decision, body}` | `decision` is `approve` or `request_changes`. `body` is optional when approving and required when asking for changes; keep Send off while it is empty, and show the platform's invalid-input answer in the field if it comes anyway. A conflict means the deliverable is no longer `submitted`: reload it and say who moved it. The platform posts the body as the reviewer's comment and wakes the team; the client posts nothing itself. Buttons are off while `content` is `pending`. |
| `DocumentView` | `IssueDocument()`, `DocRendered()`, `DocPlain()` | `deliverable.get`, whose `document` carries the text as submitted and the text it replaced | Render Markdown from the text and never insert HTML from it. What changed is computed in the browser from the two texts: by block, then by word inside a changed block; by line for a file that is not Markdown. No earlier text means a new document. A picture is a frame with its name. The review is the same `ReviewForm`; on a phone its two buttons are a bar at the bottom. |
| `PullRequestLine` | `PrLines()` | `deliverable.list` (the `pull_request` of each deliverable); `issue.changes` for the commit of the report | One line per pull request, newest first. Compare `head_sha` with the report's head for the repository: equal says nothing; different says which is ahead, using the repository's pushed mark. Ends with the review state of the deliverable for an open one. |
| `DocumentChip` | `docChip()` | The `document` of a file entry in `issue.changes` | The chip shows on every file whose entry has `document`. Read rendered shows only where a document deliverable of the issue has the same path. |
| `CompactionEvent` | `CompactEvent()`, `CompactStep()` in `screens-intake.js` | The events `compaction {trigger, tokens_before, tokens_after, summary}` and `context.restored {hash, outcome, via}`; the notice `compaction_failed`; the run's count of compactions | Every field of `compaction` may be null: leave out the row, and say so in one sentence when neither size is there. `outcome` is `in_force` or `redelivered`; `via` `steer` adds that it reached the agent with its next request. With no `context.restored` after a compaction: "Not checked yet." A failed compaction is a line at its step and is not counted. |
| `CompactAtRow` | `CompactRow()` | The team's `settings.compaction.threshold_tokens`; the harness's compaction capability | A number field from 10,000 to 10,000,000, or empty for null. Where the harness reports no threshold to set, the row is text. Owners and admins edit; a member reads text. |

### 2.8 Notifications and the inbox as the platform has them

ux.md 6.3 and section 8 specify these screens, inventory rows 1 and 58 to 60 list their states and routes, and 17.6 lists what is assumed and what is drawn ahead of the platform. This is what each one reads and calls.

| Component | Drawn in | Reads and calls | Notes |
| - | - | - | - |
| `InboxList`, `InboxTabs` | `Screens.inbox` in `screen-inbox.js` | `notification.list` with `filter=action_required` for Needs you; with `filter=all`, or `unread` for Unread only, for Updates; `notification.count` | The number everywhere is `action_required`. Updates leaves out the cards that are in Needs you (`action_required` with no `resolved_at`) and shows a dot while a loaded row has no `read_at`. Pages by `next_cursor` behind Show earlier. Follow the `notification` and `notification_count` changes of the change feed; a new card does not report the count, so count it in. |
| `NotificationRow` | `NtfRow()`, `NtfUpdateRow()`, `ntfEnd()` in `screens-notify.js`; `InboxRow()` | A `Notification`: `kind`, `issue` (may be null), `title`, `excerpt`, `action_required`, `created_at`, `read_at`, `resolved_at`, `url` | The word for a kind is the client's; the title is shown as sent. The avatar is the issue's team, read from the issue. With no issue the row names Usage and budgets and opens it. The controls of an ask, an approval, a review and a hold come from that request, matched by issue and kind among the member's open requests; with none or several, the row has Open the issue, which goes to `url`. A row with `resolved_at` in Needs you folds to the settled line. |
| `ReadToggle`, `MarkAllRead` | `ntfEnd()`, `NtfTools()` | `notification.mark_read {ids, read}`; `notification.mark_all_read {before}`; opening an issue calls `issue.mark_read`, which marks its cards | `before` is the time the list was drawn. Say how many were marked from `updated`. |
| `PushOffer`, `PushOnThisDevice` | `NtfOffer()`, `NotificationSettings()` | `push.public_key`, the browser's subscribe, `push_subscription.create {endpoint, keys, device}`; `push_subscription.delete` to turn off | Ask the browser only after the press. The states come from the browser (permission, support, an installed app on an iPhone) and from whether the stored subscription id is still in `push_subscription.list`. Keep the returned id locally to know this device. |
| `DeviceList` | `NotificationSettings()` | `push_subscription.list`, `push_subscription.delete` | `device`, `created_at`, `last_success_at`, `failed_count`. Above zero, show the failing sentence. |
| `PushRules` | `NotificationSettings()`, `PUSH_RULES` | `notification_rules.get`, `notification_rules.update {push_kinds}` | One switch per kind; send the whole list on each change, and null for Back to the defaults. `default` says which closing line to show. A failed save puts the switch back. |

### 2.9 The Drive as the platform has it

ux.md 6.12 specifies these screens, inventory rows 61 to 64 list their states and routes, and 17.7 lists what is assumed and what is drawn ahead of the platform. This is what each one reads and calls. Every call names the Drive with `scope` (organization, project, team, member) and, for a project or a team, `scope_id`.

| Component | Drawn in | Reads and calls | Notes |
| - | - | - | - |
| `DrivePicker` | `DrvNav()` in `screens-drive.js` | `project.list`, `team.list` | There is no list of Drives. The organization's, each project with its teams, then the member's own. Remember the last one opened. |
| `DriveHeading` | `DrvHead()`, `drvOf()` | The project or team, and the member's role | The two lines per kind are the client's. Whether the person may write: an owner or admin on the organization's Drive, anyone on the others they can open. |
| `DriveFolder`, `DriveRow` | `DrvFolder()`, `DrvRows()`, `DrvTools()`, `DrvCrumbs()` | `drive.list {prefix, include_deleted}` → `{drive, files, truncated}` | Folders are made from the paths under the prefix. `drive.id` null or no files is the empty state; `truncated` is the 1,000 sentence. A file's `written_by` carries ids: join the member, the team and its lead's name, and read `run.get` once per run for the issue key. Follow `drive_file` changes and update rows in place. |
| `KeptNames` | `DrvRows()`, `DRV_RESERVED` | Nothing | Three fixed rows at the top level. They link to the owner's Context. |
| `DriveFile` | `DrvFileView()`, `drvMd()` | `drive.read {path, version?}` → `{file, version, text, content_base64}` | Text when `text` is not null; Markdown when the media type is text/markdown or the path ends in .md. Render with the document view's renderer. Do not show text over 1 MB. A deleted file answers not found without a version: read `drive.history` and show the deleted state. On a `drive_file` change for the open path, show the bar and leave the text. |
| `DriveHistory` | `DrvHistory()` | `drive.history {limit, before_version}`, `drive.restore {path, version}` | Page with `next_before_version`. `restored_from_version` and `replaced_version` give the two origin lines. A restore can be refused with `drive_full` until it stops counting against the quota. |
| `DriveEditor`, `NewFile`, `UploadFile` | `DrvForm()` | `drive.write {path, text or content_base64, expected_version}` | Always send `expected_version`: the version read, or 0 for a new file. Check the path, the kept names, 1 byte to 10 MB before sending. On `drive_conflict` read the file again for the newer version and its author, and never take them from the refusal's sentence; "does not exist" means it was deleted, and saving sends 0. Keep the text through every refusal. |
| `DeleteFile` | `Actions["drv-delete"]`, `Dialogs["drive-delete"]` | `drive.delete`; Undo is `drive.restore` with the version that was current | Ask first only while the session knows the Drive is full, and only until a restore stops counting against the quota (ux.md 17.7). |
| `DriveFullCard` | `DrvFull()` | The last `drive_full` refusal of this session | Show the client's sentence and, under it, the platform's as sent. There is nothing to poll. |

### 2.10 People and access as the platform and the web client have them

ux.md 6.13 specifies these screens, inventory rows 65 to 70 list their states and routes, and 17.8 lists what is assumed. The first four components exist in the web client; the table says what the drawing adds to each. The rest is not built.

| Component | Drawn in | Reads and calls | Notes |
| - | - | - | - |
| `AuthPage`, `AuthForm` | `AuthPage()`, `authField()` in `screens-people.js` | The session | Built. One card; fields at 16 px on a phone; the error above the button with `role="alert"`. |
| `SignIn`, `Setup`, `Invite` | `Screens["sign-in"]`, `Screens.setup`, `Screens.invite` | Sign in; first-run setup; the invitation's preview and its acceptance | Built. Added: until when the link works (`expires_at`), the slug and key prefix filled from the name. |
| `MemberSettings` | `MembersSettings()` | `member.list`, `member.update {role}`, `invitation.create {role, email}`, `invitation.list`, `invitation.revoke` | Built. Added: the avatar and **You**; "Responsible for", from the teams' `responsible_member_id`; on a pending invitation `invited_by`, `expires_at` and "anyone with the link"; "Shown only now" under the link; a toast after a role change; the reason on a role that cannot be changed. |
| `VisibilityBlock` | `SeenByBlock()` | `project.update {visibility}` or `team.update {visibility}`; `access_grant.list {project_id or team_id}`; `member.list` | Not built. Owners and admins come from `member.list` by role; the granted members from the list, with `granted_by_member_id` and `created_at`. Controls only for owners and admins. |
| `MakePrivateDialog` | `Dialogs["make-private"]` | `member.list`, `access_grant.list`; then `access_grant.add` per ticked member and the update | Not built. Who loses it: members who are not owners or admins and have no access, and for a team only those who see its project. Add the access first, then change the visibility, so nobody loses sight in between. |
| `GiveAccessDialog` | `Dialogs["give-access"]` | `access_grant.add {member_id}` per ticked member | Not built. Giving twice changes nothing, so a repeat is safe. |
| `RemoveAccess` | `Actions["acc-remove"]` | `access_grant.remove` | Not built. Works from the member's next request. |
| `PrivateMark` | `PrivateMark()` | `visibility` of the project or team | Not built. The word "Private" wherever there is room; an icon with a screen-reader word elsewhere. |
| `NothingHere` | `Screens.nothing` | A not-found answer for a project, a team or an issue | Not built. One page for missing and private. |
| `SignOut` | The organization's menu; More | The session | Built on More and in the desktop app. |

### 2.11 Settings, usage and the checklist as the web client has them

ux.md 6.7, 6.8 and 6.9 specify these, inventory rows 71 to 73 list their states and routes, and 17.9 lists the differences. Every component here exists in the web client; the table says what the drawing adds or moves.

| Component | Drawn in | Reads and calls | Notes |
| - | - | - | - |
| `SecretSettings` | `SecretsBlock()`, `secretForm()`, `Dialogs["secret-delete"]` in `screens-secrets.js` | `secret.list`, `secret.set`, `secret.delete`, each with its scope | Built. Four scopes: member, organization, project, issue. The issue's block is drawn at the foot of the Overview; the client has it under the issue. Added: on a project's row, that it is used instead of the organization's secret of the same name. |
| `GitHubSettings` | `GitHubSettings()` | `github_app.get`, `github_app.create`, `github_installation.list`, `github_installation.connect` | Built. The line at the top is the answer GitHub's return carried, one of the eleven sentences in ux.md 6.8. Added: a suspended installation says what follows, and the App and its installations are two blocks. |
| `UsageTable` by model | `UsageByModel()` | `usage.summary` by model | Built. The drawing keeps teams nested under their project with the budget bar; the client has three flat tables. |
| `PricesBlock` | `PricesBlock()` | `model_price.list`, `model_price.set` | Built. On a phone a price is a card. |
| `NewBudget`, `Raise` | `Dialogs["new-budget"]`, `Dialogs.raise` | `budget.list`, `budget.set` | Built in the page; drawn as dialogs. The sentence about a money budget shows when the measure is cost and no price is set. |
| `WelcomePage` | `Screens.welcome` | The five facts: a worker online, a harness ready, a project, a team, an issue | Built. Steps, words and buttons as the client has them: Done, Next, Later; a button on every step that is not done. The gremlin beside the title is the drawing's. |

### 2.12 The desktop app, adding a worker and More as they are built

ux.md 6.5 ("Adding a worker") and section 12 specify these, inventory rows 18, 23, 24 and 74 to 76 list their states and routes, and 17.10 lists the differences. Every component exists in the web client or the desktop app.

| Component | Drawn in | Reads and calls | Notes |
| - | - | - | - |
| `AddWorkerDialog`, `PairComputer` | `Dialogs.pair`, `PairComputer()` in `screens-desktop.js` | The pairing's lookup and confirm by code; `worker.remove`; the workers list while it waits | Built. The same three steps serve the dialog and the page `/workers/pair`. Drawn ahead of it, for WRK-3: the **Worker name** field, prefilled with the host name, and the tick "I am setting this computer up right now.", with Confirm pairing off until it is set. Added: the line and link to the worker after pairing. |
| `ServerEnrollment` | `ServerEnrollment()` | Create and revoke an enrollment token; the tokens list and the workers list, every two seconds | Built. Owners and admins only. The token is held in memory and copied, never rendered. |
| `desktop.instance`, `desktop.sign-in` | `DesktopInstance()`, `DesktopSignIn()` | The app's saved address; a session for a native client | Built. Outside the shell, on the card of sign in. |
| `ThisComputer` | `Screens["this-computer"]` | The host's worker status every two seconds; start, confirm and cancel a pairing; sign out; save the address | Built. In a browser the route says it is only in the desktop app. |
| The tray | `TrayBuilt()` on `/desktop` | The host's worker view | Built: three lines. The designed tray is drawn under it. |
| `MorePage` | `Screens.more` | The role; whether the app is installed and whether the browser offers to install it | Built. The drawing adds the person at the top and Drive, and links the two notification rows. |

### 2.13 Moving an issue or a team to another worker, ahead of its build

ux.md 6.4 ("Move to another worker") specifies it, inventory rows 15 and 77 list its states and routes, and 17.11 lists what is assumed and which fields it still needs. It was drawn ahead of the build. The platform's operations are `relocation.preflight`, `relocation.start`, `relocation.get`, `relocation.list` and `relocation.cancel`; 6.4 quotes their twelve causes, and 17.14 lists where a web client built on them differs from the drawing.

| Component | Drawn in | Reads and calls | Notes |
| - | - | - | - |
| `MoveDialog` | `Dialogs.move`, `mvBefore()`, `mvAfter()` in `screens-move.js` | `worker.list` for the targets; `relocation.preflight` on every change of target and again after a sign-in; `relocation.start`; `relocation.get` while it is open; `relocation.cancel` | One component for a team and for one issue. A cause's sentence and the two sentences Travels and Stays behind are shown as they come. Only a missing credential leaves the button on. A finished move shows one line for each issue's copy on the source, from the copy's state. |
| `MoveBanner` | `MoveBanner()` | `relocation.list` by team or by issue, the newest | On the team's page and on the issue. It shows a move that is not finished, and a finished one that left something behind. |
| The header button and the Settings rows | `MoveHeadBtn()`, `MoveRowBtn()`, `MoveRowWho()`, `LastMove()` | The role and the team's responsible member; `relocation.list` | Nobody else gets a button; a sentence says who can. |
| The issue while it moves and after | `RUNSTATE.moving`, the notice of `RUNSTATE.reseeded`, `OwnTarget()` | The hold with the reason `moving`; the run's notice `session_reseeded`, with no reason until the platform gives one; the issue's own worker | The status line has no action, because this hold clears by itself. |

### 2.14 Tokens, connected apps and signing in a device, ahead of their build

ux.md 6.14 specifies them, inventory rows 78 to 80 list their states and routes, and 17.12 lists what is assumed and which fields they still need. When this was written nothing of them existed. Settings → Tokens is in the web client since, and the device page's operations are built (2.17). The consent page's operations are built too (2.18).

| Component | Drawn in | Reads and calls | Notes |
| - | - | - | - |
| `ConsentPage` at `/oauth/consent` | `ConsentPage()` in `screens-tokens.js` | `GET /v1/session` for the person's organizations; `oauth_request.get` by the `request` in the address, called in the organization on the page; `oauth_request.approve` with the request, that organization's `id` and the ticked scopes; `oauth_request.deny`; then `redirect_to` | Outside the shell, on the card of sign in. The host of `redirect_uri` is the largest line. The client's kind decides between the Published at line and the warning, and its name is only quoted. Only requested scopes are listed, and only `read` and `issues` start ticked; an elevated one carries its line. Both answers leave the page for the client. With `error=` in the address it shows one of two fixed pages and calls nothing (2.18). |
| `DevicePage` at `/device` | `DevicePage()` | `GET /v1/session` for the person's organizations and roles; `device_request.lookup` by the code, called in the organization on the page (`Gremlet-Organization`) and again when another is chosen; `device_request.approve` with the code, that organization's `id` and the ticked scopes; `device_request.deny` | A link with `?code=` skips the first step. `requested_at` and `requested_from` open the card, inside the warning. `expires_at` is the time the code works until, and the page turns to "This code no longer works" at it. A scope is listed when `requested`, turned off unless `allowed_by_role`, and starts ticked only when it is `read` or `issues`; an `elevated` one carries its line. Choosing an organization throws the ticks away. |
| `TokensSettings` | `TokensSettings()`, `Dialogs["token-new"]`, `["token-made"]`, `["token-revoke"]`, `["app-revoke"]` | `api_token.list`, `api_token.create`, `api_token.revoke`; `oauth_authorization.list` and `.revoke` | A new section of the You group. The token's value lives only in the dialog that shows it. The list of sign-ins is 2.19. |
| The scope checkboxes | `tkScopes()` | The scopes with their names and sentences as the platform sends them: `name`, `description`, `allowed_by_role`, `elevated` | One component for the consent page, the device page and New token. An elevated scope carries its line. The device page and the consent page each list their organizations themselves (`dvOrgs()`, `ocOrgs()`), because a choice there reads again. |
| Revoke tokens and connected apps | `EndAccessBtn()`, `Dialogs["end-access"]` in `screens-tokens.js`, placed by `MembersSettings()` | `member.revoke_credentials` | Owners and admins; on an owner's row only for an owner. It ends tokens, connected apps and CLI sign-ins, not browser sessions, and the dialog says so. |

### 2.15 Where the web client and the drawing differ

ux.md 17.13 (rows 146 to 159) lists, for the issue filters, the team's settings, the roster, the project page, the inbox and the notification settings, what the web client has, what the design shows, and which side gives way. Eight rows asked something of the build. Five are built since: a picker by name in place of a typed ID (146, 148, 149), two project tabs (155), and the team that raised a card in the card's title (157). Three are left: the question before a team becomes private (150), named capabilities (151), and tool names for each harness (153). They were read again in 17.17: the first two can be built now in the form 2.19 gives, and the third still waits for the platform. Seven rows take the build's answer into the design; the prototype still shows the earlier drawing there (146, 152, 153, 154, 156, 158, 159).

### 2.16 The move and the project's Context tab against what is built

ux.md 17.14 (rows 160 to 166) lists what is left after 6.4 was amended to the move's operations and the project's Context tab to the web client. Three rows wait on the platform: whether a moved issue's session continued (160); sentences that name the worker and the issue, give a move under way as a field and name no operation (164); and an issue's own responsible member moving that issue (165). Two rows changed the drawing: a waiting move shows its own sentence and a link to the issue that carries the ask, with no name (161), and no option of Move to is turned off (163). Who moved an issue by itself is read from the list of its moves when that list is loaded (162). `ProjectContext()` in `screens-projects.js` draws the tab as built, instructions and project rules, and keeps what is left for the build: each team under the sentence about memory, with a link to its Context, and Propose a rule with the rules kept in a repository (166).

### 2.17 Signing in the CLI against what is built

ux.md 17.15 (rows 167 to 174) lists the device page against `device_request.lookup`, `.approve` and `.deny`, which are built for a signed-in session only. Three rows changed the drawing: one organization for each read of a code, with the list from the session and a new read on every choice (167); the scopes always listed, with only `read` and `issues` ticked from the start and the elevated ones carrying their warning (168); and the age, the time and the address of the request at the top of the card (170). `DevicePage()` in `screens-tokens.js` draws all three. The page never names a scope the CLI did not ask for (169), has one state for a code that ran out or was answered, because the platform gives one answer for an unknown, an expired and an answered code (173), and counts on five such answers in ten minutes stopping every read (172). `TK_SCOPES` is now the platform's table of nine scopes, on the consent page and in New token as well (171). Whether the requesting address is the caller's own is not drawn, and no field is asked for it (170). One row waits on the platform: refusing a scope the CLI did not ask for (169). On the consent page an elevated scope an app asked for starts unticked too, with its line and the warning that names the ticked ones, and the other scopes the role holds stay ticked (174); `ConsentPage()` draws it.

### 2.18 Connecting an app against what is built

ux.md 17.16 (rows 175 to 182) lists the consent page against `oauth_request.get`, `.approve` and `.deny`, which are built for a signed-in session only. `ConsentPage()` in `screens-tokens.js` draws it. What the page does with the answer:
- The largest line is the host of `redirect_uri`, never `client.host`: for a client of kind `metadata_document` that field is where the client is published. Show the host as it comes, in full and in ASCII, and the port for an address on the machine itself (175).
- `client.name` is only ever quoted. `client.kind` `registered` gets "Not verified." whatever the name; `metadata_document` gets "Published at" and `client.host`, with no mark of success, and a line when that host is not the one the person is sent to (176, 214).
- A scope is listed when `requested` and turned off unless `allowed_by_role`. It starts ticked only when it is `read` or `issues`, whatever the role holds, as on the device page (213).
- The organization works as on the device page: the list from `GET /v1/session`, `oauth_request.get` called again in the organization that is chosen, and the ticks thrown away (177).
- After `approve` or `deny`, go to `redirect_to` at once and keep it nowhere: it holds the code. The title of that moment names the host, not the app.
- With `error=unknown_client` or `error=redirect_mismatch` in the address, the page calls nothing and shows fixed words. It never renders `error_description` or `client`, and renders `redirect_host` only when it is a host name, as text. No element on those pages leads to the client (178).
- `expires_at` turns an open page to "This request is no longer valid"; `requested_at` and `requested_from` are not shown (180).

On Settings → Tokens a connected app's row shows `client.host` beside its name (181).

### 2.19 The sign-ins list, and three rows read again

ux.md 17.17 (rows 183 to 195). `TokensSettings()`, `tkAppRow()` and `Dialogs["app-revoke"]` in `screens-tokens.js` draw the list, `TeamTools()` in `screens-teams.js` the block of a team's tools, and `Dialogs["make-private"]` with `access=roles` the question as it can be asked now.

The list of connected apps and CLI sign-ins is the second block of Settings → Tokens:

- `oauth_authorization.list` (`GET /v1/oauth-authorizations`, with `limit`, 50 unless given, and `cursor`), called in the organization the person is in. It answers `items`, newest first, and `next_cursor`, which is null on the last page: **Show more** while it is not. Only sign-ins that still work are in it.
- A row is one item. Key it by `id`, because names repeat.
- `client.kind` `builtin` shows `client.name` as it is, with "part of Gremlet"; `client.host` is null there. Any other kind shows the name in quotation marks and `client.host` beside it, and `registered` adds "Not verified". Decide by the kind, never by the name.
- `audiences` in the token rows' words, `mcp` as "MCP clients" and `api` as "CLI, REST and the change stream", then `scopes` joined by commas.
- "Ends" with `expires_at` as a date; "Signed in" with `signed_in_at` and its time; "Last used" with `last_used_at` and its time, or "Not used yet" when it is null.
- No row names an organization. The line above the rows names the one the session is in, and with more than one membership it adds the sentence about the others.
- **Revoke** opens the dialog for that item, and its accessible name carries the name and the time of signing in ("Revoke “Quill”, signed in 28 Nov, 10:02"). The dialog calls `oauth_authorization.revoke` with the `id`. On an answer it closes and the list is read again: "… is revoked. It is refused from its next request." when `revoked` is true, "That sign-in had already ended." when it is false or the answer is 404. Any other failure keeps the dialog, with "The sign-in could not be revoked. Try again."
- Loading, failing and empty are this list's own, whatever the token list above it shows.
- A revoke is published to the member's change stream as a change of `oauth_authorization`. Reading the list again on it keeps two open pages alike.

The block of a team's tools, in the team's settings:

- `team.get` gives `grants`, each a `capability` and a `scope`, and `repo_access`. `team.update` takes `grants` as the whole list and replaces what was there, so send every grant the team keeps, each without a scope: one written with a scope is refused. Owners and admins only.
- The platform does not send the nine names or their sentences; the web client keeps them. A name it does not grant is refused with the list of the ones it does.
- `pull_requests` is held without a grant when `repo_access` is `write` or `read`: show it ticked, with the line that says so, and as no control.
- A grant's `scope` limits nothing (row 192). Offer no field for it, and show a grant that comes with one as not limited: "Stored with a scope, “…”. The scope limits nothing: the team holds the whole group."

The question before a team becomes private:

- When the saved visibility goes from `organization` to `private`, ask before `team.update`. The people named are the items of `member.list` whose `role` is `member`. Warn when the team's `responsible_member_id` is one of them.
- When the project is private already, nobody stops seeing the team and nothing is asked. The open choice is off there, as built, and needs its line.

### 2.20 People: deactivating, a reset-password link and email, ahead of their build

ux.md 6.13 specifies them, inventory rows 68 and 81 list their states and routes, and 17.18 lists what is decided, assumed and open. Nothing of them exists yet.

| Component | Drawn in | Reads and calls | Notes |
| - | - | - | - |
| `MembersSettings` | `MembersSettings()`, `MemberActs()` and `GoneBlock()` in `screens-people.js` | `member.list`, asking for deactivated people too when the reader is an owner or admin | `email` stands before the teams when the item has it. An item with `deactivated_at` goes to Deactivated. The three actions stand on every other person's row, and on an owner's only for an owner. |
| Deactivate | `Dialogs["member-deactivate"]` | `member.responsibilities` when it opens; `member.deactivate`, whose answer is the list under Left to hand over | One line for each kind that is not empty, with a link to where it is changed. The button stays when the read fails. Sentences use the name and no pronoun. |
| Left to hand over | `Dialogs["member-duties"]` | `member.responsibilities` | Opened from a deactivated person's row, while the list is not empty. |
| Reactivate | `Dialogs["member-reactivate"]` | `member.reactivate` | Revoked tokens and sign-ins stay revoked, and the dialog says so. It also says that the holds the deactivation placed are lifted where the person is still the responsible member. |
| A reset-password link | `Dialogs["reset-link"]` | The operation that makes the link | The link lives only in the dialog that shows it: in no store, no log and no address. The refusal for another organization has its own sentence and turns the button off. |
| The page behind the link, at `/password-reset` (the prototype answers `Screens.reset` there) | `Screens.reset` | The two public addresses: one says whether the link works, one sets the password | One state for a link that is unknown, used or run out. An answer that limits the rate gets "Too many attempts. Wait before trying again." |
| The hold on an issue | `RUNSTATE.deactivating` and `RUNSTATE.deactivated` in `screens-guards.js`; the Responsible row of `PaneOverview()` | The issue's hold and its reason | A run that is in an attempt finishes first, with its sentence in the conversation. Then the status line, the sentence of the hold, and Deactivated beside the name. |
| Where a member is chosen | Not drawn | Every picker of a member | Leave out an item with `deactivated_at`. `member_deactivated` (422) from a page that was open says "… is deactivated. Choose someone else." |
| The team's usage and credential | `TeamStatusBlock()` and `CredChip()` in `screens-teams.js` | `budget.list` for the team, the worker's logins for the credential | The block sits under the header, not in it: the build's `TeamStatus` answers the same and says that the next run's limit is not readable. |
| The ten acceptance rows of the unit | `TeamChips()` and `CredChip()` (the team header), `FinishedRuns()` (the Queue tab), `HireLine()` (the chart), `ModelField()` (the roster), `InstallBlock()` (the checklist), the `i.unrouted` branch of `IssueOther()`, `RUNSTATE["team-paused"]` and `RUNSTATE.model` | `run.list` (finished runs), `budget.list` and `usage.summary` (the usage chip), the staffing policy's counts (the chart), the model list of the credential (17.19, row 218 is the gap) | The finished-runs row uses the platform's `note` and `outcome_detail` as they come. The unrouted statement's one action is **Assign**, because routing does not run again when the intake changes. |


## 3. Build order for M1

Ordered so that each step ends in something a person can use, and so that the path "empty instance to a team that works" is whole as early as possible. The prototype route for each screen is in ux.md section 5.

| # | Build | Ends with | Needs from the platform |
| - | - | - | - |
| 0 | Tokens, fonts, `GremlinAvatar`, `Status`, `Chip`, `Kbd`, `EmptyState`, `ErrorState`; restyle the existing shell to the new sidebar (Organization, then the project tree with team rows in reporting order) and bottom bar | The existing shell in the new look | nothing new |
| 1 | **Issue view, reading**: conversation with streaming, work blocks, run dividers, system lines; context pane Overview | Watching a run live | Issue, run events over the stream (RUN-4, API-2) |
| 2 | **Issue view, writing**: composer, steer and interrupt, pending strip and receipts, status line with Stop and Resume | Steering and stopping a run | Message delivery with receipts (RUN-5), stop (RUN-11) |
| 3 | **New issue** and **Issues list** | Giving work and finding it | Create and assign (ISS-4, ISS-10), list with filters |
| 4 | **Ask card** (approval and question first) in the conversation, then the **Inbox** with its three tabs, confirm and undo | Deciding from one place | Asks (ISS-9), read state (NTF-1) |
| 5 | **Workers**: list, worker page, **add a worker**, **sign-in terminal** | A paired, signed-in worker with no command line | Pairing (WRK-3), the worker's logins (AGT-4, D67), the restricted terminal (D36) |
| 6 | **Projects and teams**: the Organization page (the chart and the By project view), add a project with its staffing, the project page, the team page with Chat and Queue, **hire** a team or a tree of teams from a template, pause and resume | A project with hired teams that take an issue | Projects (WEB-2), teams that belong to a project and report to a team, organization-level templates including trees (ORG-1, ORG-2), queue (TEAM-7) |
| 6a | **Intake**: the intake team and the routing rules in project settings, the line that says how an issue was assigned, "Intake decides" in New issue | An issue nobody assigned reaches a team and says how | Intake and routing (ISS-17, ISS-18) |
| 7 | **Empty instance** checklist | The whole first-run path, joined up | the steps above |
| 8 | **Roster editor**; **Context**: effective context, rules, rule editor, memory | Seeing and changing what agents are told | Roster (TEAM-3), compiled context (CTX-16), rules, memory |
| 9 | **Usage and budgets**, the limit and budget states of the issue view, the raise ask, **API keys** in the organization's settings (D67) | Limits and budgets that explain themselves | Usage (AGT-9), limits (AGT-10), budgets (GOV-1, GOV-2) |
| 10 | The rest of **Settings**, with the theme gallery and the template browser; **staffing** on a managing team, teams hired on demand and their dismissal; the **hiring policy**, the budget under a managing team and **hire requests**; the **import preview**; **move a team**; pause all | Governance in the interface | Approval gates (GOV-3), the staffing grant with its ranges, the hiring policy and hire requests (ORG-13 to ORG-16), hiring and dismissal by a managing team, move (WRK-12), global stop (GOV-9) |
| 10a | **Repository access** on a team and in the hire dialog; the project's **Workspace** tab; repositories and disk on the worker page; the checkout queue and the disk dialog; their two states of the issue view | A large repository that fits on the machines there are | The workspace policy and its resolution (WRK-22 to WRK-27), repository access (TEAM-20) |
| 10b | **Cannot run** in New issue and on the issue; **Stuck below**; the no-progress and recovery cards; **End the run now**; "usage unknown"; **Run guards** in Settings | Work that cannot run says why, and a person can always free it | The typed cause (2.3) on issues and up the chain (ISS-15, TEAM-21), the guards and holds (RUN-16), ending a run without its worker (RUN-17), late usage (AGT-19) |
| 11 | Issues **board**; the Session, Changes, Terminal and Context panes; the compaction event in the full session and its count on the run; the remaining ask kinds | The full issue view | Sessions per agent (RUN-10), workspace diff, the workspace terminal (WRK-17, D71), compaction events (AGT-22, D69) |
| 12 | **Phone pass** on every screen above, by the rules at the end of ux.md section 13 and at 320, 360, 390 and 430 px wide (the prototype's rules are the last two blocks of `screens.css`); install as an app; **web push** | Deciding from a phone | Push subscription (NTF-2) |
| 13 | **Desktop additions**: first start, lend this computer, local worker status, tray, native notifications, quit dialog, deep links | The desktop app as a worker and a client | Architecture 12.5 |
| 14 | Command palette, the full shortcut set, the open-tabs strip | Keyboard-first use | search endpoints |

Steps 1 to 4 can be built against fixtures before the platform side exists; the prototype's data file ([prototype/src/data.js](prototype/src/data.js)) is a ready fixture of one organization with every state in it. Phone layout is not a late step in practice: build each screen at both widths as it is made, and use step 12 for what is left.

## 4. States to cover in tests

Each screen has the same checklist; the prototype's demo bar switches through it.

- Issue view: live run, needs you, stopped, worker offline, waiting on a limit, paused by budget, session re-seeded, failed, waiting for the checkout, held by a full disk, holding triggers, held for no progress, needs recovery, ended without its worker; with and without pending messages; pane open and closed; phone.
- Lists and pages: loaded, loading, empty, error, the person offline.
- Organization: the chart and the outline; a folded branch; a team with its own project and one that inherits; a team hired on demand; a dismissed team on its project.
- Staffing: each of the three modes; a range with room and a range at its top; the ask at the limit, approved and denied.
- Hiring: one team and a tree, each with the preview matching what is created. A hire request in each state, and a revision after a reply; approving twice. An import that brings defaults, one that brings none, and one that is refused.
- Hiring policy: a limit set by the organization, narrowed by a project, narrowed by a team; a project that refuses hires; a hire that passes one of several limits.
- Workspace: each of the four modes; a team waiting for a shared checkout; a parked issue; a full disk, freed; a reader with its copy; a project with no repository; the resolved policy for a writer, a reader and a team with no checkout.
- Repository access: write, read and none; a change that waits for the next run; a refused write; an agent with less than its team where the harness enforces it and where it does not.
- Cannot run: each cause, for a person who can clear it and for one who cannot; a cause that clears with time; the same cause on a parent two levels up, with one card in the inbox.
- Guards: triggers held, with a person's message going through; a no-progress hold resumed, resumed with a higher count, stopped; a run that needs recovery, ended, and its worker back with unsaved work and a late usage report.
- A blank team: each state of its form; a project without a repository; a member, who has no way in.
- Templates: built in and the organization's own; a tree with unpublished changes, published and discarded; an entry that is refused; a team saved as a new version and as a new template; a slug that is taken; archived and brought back; an import read, added, refused as unreadable, and refused because something changed since the preview.
- The project's tree: no team, one team, a tree, a parent from another project, a folded branch, a row opened; a member. Who a team reports to: a loop refused, a team hired on demand. Archiving: refused for teams under it and for a live run; the second press.
- An edit in the conversation: each kind of step of ux.md 6.1, a diff longer than 24 lines, a call that was not applied; at 320 px.
- Changes: a run going and a run ended; an earlier report; each state of the table in 6.1; a file that is binary, too large, not kept, renamed, deleted; two repositories; a phone, with a file opened and the next one reached.
- Deliverables: each kind; each content state; each review state; a review sent, refused for an empty comment, and refused because the state moved; a deliverable a person added, withdrawn. The document view: each row of its table in ux.md 6.1, What changed for Markdown and for plain text, markup that is not rendered; a phone. The pull request's line: open, merged, closed, ahead of the report and behind it, two, none.
- Compaction: each trigger; sizes missing; the standing context in force, delivered again by each route, not checked yet; a failed compaction; the team's size empty, set, out of range and not available.
- Inbox and notifications: each kind of card as a row, read and unread; a row from the notification alone; a card settled while it is on the screen; a new card with the list scrolled; a second page; Updates with unread only, all read and none; mark one read and unread, mark all read with a card arriving meanwhile. Push: each state of this device, a device whose pushes fail, a device removed, rules changed and back to the defaults; a push tapped while signed out. At 320 px.
- The Drive: each kind of Drive, as someone who writes it and as a member who only reads the organization's; a folder with deleted files shown; an empty Drive; more than 1,000 files; each row of the file table in ux.md 6.12; an edit saved, refused because someone wrote meanwhile, refused because the file was deleted, refused because the Drive is full; a new file on a kept name, on a path that exists, on the path of a deleted file; history past 50 versions; a restore, and one refused; a delete with its undo, and a delete while the Drive is full; a file changing while it is open and while it is being edited; a phone, with the editor and the history as their own screens.
- People and access: sign in with each refusal; setup with a field refused, the code refused and an instance already set up; an invitation for anyone, for one address, for an email that has an account, for another address, used or expired, for a member already, and opened in the desktop app. Members as an owner, an admin and a member; a link made and copied; an invitation revoked; a role changed, refused; one's own row and an owner's row for an admin. Who can see it on a project and on a team: open, private, as a member; a team in a private project; access to a team without its project; making it private with nobody, with some and with a responsible member ticked; giving and removing access; opening it again. A link to something private as a member without access. Members with and without email, as an owner, an admin and a member; deactivating someone with responsibilities and with none, a read of them that fails, the last owner refused; what is left to hand over; reactivating; a reset link asked for, made, refused for another organization, and failing; the page behind the link with a password too short, a link that does not work, too many attempts, and changed; an issue held because its responsible member is deactivated.
- Secrets, GitHub, prices: each scope of secrets as someone who may change it and as a member; empty, loading, failed; add with a kept name, with an empty value, and a save that fails; replace; delete, and a delete that fails; a project's secret with the name of the organization's. GitHub with no App, the App created, each answer on return, an installation suspended, an instance not set up for GitHub and one with no public address. Usage with no prices, with reports without a price, by model; a price set, and set again for the same model; a new budget of each measure and period, and a cost budget while no prices are set. Usage in a period with nothing used, with no budgets, and as a member. The checklist at each step, done, while it checks what is set up, and as a member.
- The desktop app, adding a worker, More: Add worker as an owner and as a member, in a browser and in the desktop app; a code nobody waits with, a lookup and a confirmation that fail, Confirm pairing off without the tick, a changed name, the paired computer online and not started, removed, and a removal that fails; a token made, copied, a copy and a revocation that fail, used, expired, revoked, the check failing, the worker added online and not started; the page the CLI's link opens, with and without a code. The app's first start with an address that is not one; sign-in refused; This computer in each of its six states with each sentence, signed out while a pairing waits, and opened in a browser; the tray's line in each state. More as an owner and as a member, each of the five sentences of Install the app, signing out and a sign-out that fails.
- Moving to another worker: a team and one issue; nothing chosen and a check that fails; each cause alone, and a missing credential beside a cause that refuses; a cause the reader cannot clear; an offline source; a repository fetched first; a new session; a file that stays behind; a pool; the move waiting, fetching, cutting over, done, with one issue left behind, from what was saved, failed and cancelled; each state of the source's copy, and newer work left on the source; Cancel before the cut-over and none after; the banner in each state; someone who may not move; an issue with its own worker.
- Tokens, connected apps, the device page: consent for a published app, one that registered itself, one whose name looks like Gremlet's own, one on the same computer and a published one that returns to another host, with the return host as the largest line on each; one and several organizations, and the request read again in another; a role that lacks some of the scopes, and all of them; an elevated scope the app asked for, not ticked and ticked; nothing ticked; a request that is gone; the two pages for an app that cannot be trusted, showing nothing the address carries but a host name and leading nowhere; allow and deny, each leaving for the return address, and an allow that fails. The device page with no code, a wrong one and too many; where the sign-in came from; one organization and several, another one chosen, the code read again there, and a read that fails; the scopes for each role with only read and issues ticked, an elevated one ticked, nothing ticked, and a role that allows nothing; a CLI that asked for less; an approval refused because the page showed another organization; approved, denied, and a code that no longer works, on approving and when its time passes. Tokens empty, loading and failing, and the sign-ins the same by themselves; more sign-ins than a page; two sign-ins of the CLI, a client under the CLI's name, a long name and a sign-in not used yet; an expired and a revoked token; New token with each refusal; the token shown once, copied, and a copy that fails; revoking a token and a sign-in, a revocation that fails, and a sign-in that had already ended; a member's fewer scopes; Revoke tokens and connected apps as an owner and as an admin. A team's tools for a team with and without repository access and for a managing team, a grant with a scope kept on saving, and a member. The question before a team becomes private, with and without a responsible member among those who stop seeing it, and none in a private project.
- Asks: each kind; answerable and not; reversible (undo) and irreversible (second press).
- Themes: every built-in theme in light and dark. The generator's test covers the values; look at the issue view with a live run, the inbox, the organization chart and Usage in each. Reduced motion.
