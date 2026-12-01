# Design

How Gremlet looks and behaves. Start with ux.md.

| File | What it is |
| - | - |
| [ux.md](ux.md) | The UX design: principles, information architecture, every P0 screen with its states, the flows, keyboard, notifications, voice, motion, accessibility, what the desktop app adds, and the open product questions. |
| [themes.md](themes.md) | The themes: what a theme is, the twelve built in, the contrast each must reach, how to add one. |
| [handoff.md](handoff.md) | For engineers: token changes for `packages/tokens`, components `packages/ui` lacks, build order for M1. |
| [prototype/index.html](prototype/index.html) | The clickable prototype, in every built-in theme. One self-contained file: open it in a browser. |
| [themes.mjs](themes.mjs) | The built-in themes as data, the rule that completes a theme from a few colours, and the contrast check. |
| [prototype/src](prototype/src) | The prototype's sources: plain JavaScript and CSS, no framework, no dependencies. |
| [build.mjs](build.mjs) | Builds the prototype from the sources and the themes: `node docs/design/build.mjs`. It stops if a theme misses its contrast. |

## Using the prototype

Open `prototype/index.html`. The bar at the top jumps between screens, puts the current screen into a state (a live run, needs you, stopped, worker offline, waiting on a limit, paused by budget, waiting for the checkout, a full disk, held triggers, no progress, needs recovery, ended without its worker; loading, empty, error, offline) and switches the theme and the mode. Everything else is clickable: pick a theme in Settings under Appearance, send a message while the run works and watch it wait in the pending strip, answer an ask in the inbox and undo it, answer a question in your own words, mark a manual step done, save a secret, approve what an agent tried at a harness prompt, take over an issue whose ask waits on someone else, pair a worker, sign a worker in to a harness, take a login that is already on a machine into use or stop using one, change which provider's login oh-my-pi uses on mira-mbp, set an organization API key and remove one, forbid subscription logins through unofficial clients in Security and see a worker's login go unused, add a project and pick its staffing, hire a team or a tree of teams from a template, fold a branch of the organization chart, change a managing team's staffing, move a team, add a routing rule to a project's intake and create an issue that intake routes, open a terminal in an issue's workspace, read a compaction in the lead's session, read a hire request and answer the one that waits, open the preview of a template file and of one that is refused, change a project's checkout mode and see what applies to a team on a worker, change a team's repository access, free space on a full disk, end a run without its worker and bring the worker back.

The address after `#` is the route and its query holds the state, so any view can be linked:

| Parameter | Values |
| - | - |
| route | `/inbox`, `/issues`, `/issue/GRM-142`, `/issue/GRM-142/changes`, `/issue/GRM-142/doc`, `/org`, `/projects`, `/project/<KEY>` with `/issues`, `/context`, `/workspace` or `/settings`, `/team/<id>` with `/issues`, `/roster`, `/context` or `/settings`, `/workers`, `/worker/<id>`, `/usage`, `/settings/<section>`, `/welcome`, `/desktop`, `/more` |
| `theme` | `soot`, `tide`, `dusk`, `kiln`, `fog`, `fuse`, `graphite`, `ledger`, `machine`, `blueprint`, `arcade`, `chalk` |
| `mode` | `light`, `dark`; without it the prototype follows the device |
| `run` | `live`, `needs`, `stopped`, `worker-offline`, `limit`, `budget`, `reseeded`, `checkout`, `disk`, `container`, `provider`, `capped`, `noprogress`, `recovery`, `ended`. It is the state of Core team's run on GRM-142, and the issues that wait on it, the inbox, the issue list, Usage and the Workspace tab follow it. |
| `scenario` | `normal`, `loading`, `empty`, `error`, `offline` |
| `pane` | `overview`, `session`, `changes`, `terminal`, `context` |
| `edits` | `all`: on GRM-142, every kind of edit step in the conversation (a new file, a deleted one, a renamed one, an edit by oh-my-pi, a call that was not applied) |
| `chg` | on `/issue/GRM-142/changes` and the pane's Changes tab: `none` (no run has finished), `clean` (a report with no change), `first` (nothing committed), `unpushed`, `partly` (not all commits pushed), `repos` (two repositories), `big` (a diff too large to show: `&scope=committed&file=9`), `notkept` (a diff that was not kept: `&scope=committed&file=7`), `readonly`, `norepo`, `released`, `loading`, `error`. With `run=live` (the default) the view shows run 2's report, because run 3 is still going; with `run=needs` or `run=ended` it shows run 3's, which has files not committed. |
| `scope`, `file`, `report` | on the Changes view: `scope=committed` or `uncommitted`; `file=N` opens the Nth file of that scope, which on a phone is the diff's own screen; `report=1`, `2` or `3` shows what was reported when that run ended |
| `tpl`, `step`, `blank` | with `dialog=hire`: `tpl=blank` chooses the blank team, `step=2` opens its Setup, and `blank` is a state of that form: `noworker`, `omp`, `taken`, `refused`, `sending`. On `/settings/templates`, `tpl` selects a template: `org`, `mgmt`, `dev`, `writing`, `ours` |
| `edit`, `bad` | on `/settings/templates?tpl=ours`: `edit=1` opens Change the tree, and `bad=1` shows entries that are refused |
| `tree` | `empty`: a project's Teams tab with no team |
| `imp` | with `dialog=import`: `reading`, `unreadable`, `done`, `changed` |
| `kind`, `err` | with `dialog=save-template`: `kind=new` for a new template, `err=slug` for a name whose slug is taken. On `/issue/GRM-142`: `kind=branch` or `link` draws the second deliverable as a branch or a link instead of a document |
| `term` | `open`, `ended`: the terminal of the Terminal pane, open or ended by itself; without it, not opened yet |
| `agent` | `Rivet`, `Fizz`, `Snag`: one agent's full session on GRM-142. Rivet's holds the compaction event. |
| `compact` | with `agent=Rivet`, the compaction event: `manual` (on request), `nosize` (the harness gave no sizes), `inforce` (the standing context was still in force), `steer` (delivered again with the next request), `unchecked` (not checked yet), `failed` (a compaction that failed). `unseen`: what the session and the run's summary say for a harness that reports no compaction |
| `dlv`, `rev`, `dc`, `dv` | on `/issue/GRM-142` and `/issue/GRM-142/doc`, the document deliverable: `dlv=approved`, `changes`, `withdrawn` or `person` (added by a person); `rev=approve`, `changes`, `typed`, `sending` or `moved` (someone else reviewed it meanwhile); `dc=pending`, `large`, `binary` or `notpushed` (with `kind=branch`). `dv=pr` applies `dlv` and `rev` to the pull request's card instead |
| `doc`, `docs` | on `/issue/GRM-142/doc`: `doc=changed` or `source` for What changed and Source; `docs=new`, `same`, `pending`, `large`, `binary`, `plain`, `markup`, `later`, `loading` or `error` |
| `pr` | on the Changes view and the pane's Changes tab, the pull request's line: `merged`, `closed`, `behind` (with `chg=partly`), `ahead`, `two`, `none` |
| `cmp` | on a team's Settings, Compact the context at: `set`, `range` (a number out of range), `none` (a harness with no threshold) |
| `as` | `member`: on a project's Teams tab, a team's Settings and Team templates, what a member who is not an owner or admin sees; on GRM-145, what a member who cannot clear the cause sees; in the inbox under Waiting on others, what a member who may not update the issue sees |
| `ask` | `ten`: Management's question in the inbox with ten options, the most an ask carries |
| `login` | on a worker's page: `expired` or `unknown` for its first signed-in login, `forbidden` for the organization's rule against unofficial clients (it also sets Security), `offline` for a worker that cannot be signed in now |
| `tab` | `needs`, `others`, `updates` (inbox) |
| `ntf`, `upd` | on `/inbox`: `ntf=plain` (rows drawn from the notification alone), `settled` (a card settled while it is on the screen), `new` (the pill for a new card), `more`, `loadingmore`. With `tab=updates`: `upd=unread` (unread only), `allread`, `caughtup` (unread only, with none), `empty` |
| `push`, `dev`, `rules` | on `/inbox`: `push=offer` or `iphone`, the line that offers push. On `/settings/notifications`: `push=off`, `asking`, `blocked`, `unsupported`, `iphone`, `failed`, `ended` (without it, on); `dev=none` or `failing` for Your devices; `rules=changed` for push rules that are not the defaults |
| `view` | `list`, `board` (issues) |
| `dialog` | `new-issue`, `palette`, `keys`, `project`, `hire`, `pause`, `stop-all`, `move`, `pair`, `signin`, `stop-login`, `api-key`, `remove-key`, `route-rule`, `rule`, `raise`, `quit`, `hire-request`, `import`, `checkout`, `disk`, `end-run`, `save-template`, `export-template`, `archive-template`, `reports-to`, `archive-team`, `hire-one`, `dismiss-team`, `keep-team` |
| `arg` | the subject of a dialog: a project key for `hire` and `new-issue` (`dialog=hire&arg=LCH`), a team for `pause` and `move`, a harness and a worker for `signin` and `stop-login` (`arg=Codex CLI|atlas`; `arg=Claude Code|mira-mbp|use` for a login already on the machine; `arg=oh-my-pi|mira-mbp|use` for the list of providers oh-my-pi is signed in to there; `arg=oh-my-pi|mira-mbp||OpenAI` for oh-my-pi's notice with the provider already chosen; `arg=oh-my-pi|atlas` for a worker in containers, where oh-my-pi is not signed in at all), a harness, and for oh-my-pi a provider, for `api-key` and `remove-key` (`arg=Codex CLI`, `arg=oh-my-pi|Google`), a project and optionally a rule's position for `route-rule` (`arg=GRM|0`), a request for `hire-request` (`H-7` waiting, `H-6` ready, `H-8` draft, `H-5` denied, `H-3` withdrawn, `H-9` waiting for a worker, `H-10` refused, `H-11` failed, `H-4` nobody answered), a managing team and a kind of team for `hire-one` (`arg=mgmt|dev`; `arg=mgmt|writing|revive` brings Docs team back), a team for `dismiss-team` and `keep-team` (`arg=core2`), a team for `save-template`, `reports-to` and `archive-team` (`arg=core`, `mgmt`, `web`, `core2`), a template or a team for `export-template` (`arg=org`, `arg=core`), a template for `archive-template` (`arg=writing`) |
| `pol` | `looser`: on a project's settings, a hiring limit set looser than the organization's, refused in its field |
| `refusal` | with `dialog=hire-request&arg=H-10`, the reason the platform refused: `staffing_off`, `project_closed`, `free_team_exists`, `account_limited`, `budget_exceeds_parent`, `over_max_budget_per_hire`, `no_template`, `no_child_entry`, `team_archived` |
| `cap` | `again`: with `arg=H-9`, the capacity ask asked a second time |
| `who` | `approver`: with `arg=H-7`, a request that waits for the member the hiring policy names |
| `h1` | with `dialog=hire-one`: `limit` (a limit is passed), `refused`, `capacity` (nothing could run the team), `sending`, `tree` (the hire makes more than one team) |
| `dis`, `keep` | with `dialog=dismiss-team`: `busy`, `standing`, `tree`. With `dialog=keep-team`: `over`, a team above the top of its range |
| `chrome=0` | hides the demo bar |

Resize the window under 760 px, use the browser's device mode, or open the file on a phone, for the phone layout. There the bar at the top is one line: the screen picker, and **Demo options**, which opens the state, the theme and the mode.

What is faked: sending a message is acknowledged after a moment; answers update the inbox count and can be undone for five seconds unless the action is irreversible; pairing accepts any eight-character code; sign-in ends when you say you finished; the terminal in an issue's workspace is a picture of one; a saved API key or secret is not kept. The prototype shows a harness that reports its compactions and one that does not on the same team, to draw both cases; what a pull request's card says about checks is drawn ahead of the platform (ux.md 17.5). The data is one fixed scenario, "Gremlet builds Gremlet": five teams in a tree and two projects. Management reports to a person and may hire inside its ranges. Under it, in the Gremlet project (a repository), are Core team, Web team and Core team 2, which Management hired on demand. Launch team is also under it and works in the Launch project (no repository). Management only reads the repository; the other teams write. On atlas the project's writing teams take turns on one shared checkout, mira-mbp uses Mira's own checkout, and tomas-mbp keeps a worktree per issue. Three harnesses; three people, two laptops and a server. Steps inside a dialog (the hire steps, the staffing step of Add a project) and a folded branch are not in the address; click through to them.

Where the prototype and ux.md differ, ux.md is the specification: the prototype draws the screens and the main path through each flow, not every state the document describes.

## Changing it

Edit the files in `prototype/src` and run `node docs/design/build.mjs`. Do not edit `prototype/index.html` by hand; it is generated, and committed so that the prototype opens with no build step. The prototype is a design artefact, not product code: it shares token names with `packages/tokens` and nothing else.
