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

Open `prototype/index.html`. The bar at the top jumps between screens, puts the current screen into a state (a live run, needs you, stopped, worker offline, waiting on a limit, paused by budget; loading, empty, error, offline) and switches the theme and the mode. Everything else is clickable: pick a theme in Settings under Appearance, send a message while the run works and watch it wait in the pending strip, answer an ask in the inbox and undo it, pair a worker, sign in to a harness, add a project and pick its staffing, hire a team or a tree of teams from a template, fold a branch of the organization chart, change a managing team's staffing, move a team.

The address after `#` is the route and its query holds the state, so any view can be linked:

| Parameter | Values |
| - | - |
| route | `/inbox`, `/issues`, `/issue/GRM-142`, `/org`, `/projects`, `/project/<KEY>` with `/issues`, `/context` or `/settings`, `/team/<id>` with `/issues`, `/roster`, `/context` or `/settings`, `/workers`, `/worker/<id>`, `/usage`, `/settings/<section>`, `/welcome`, `/desktop`, `/more` |
| `theme` | `soot`, `tide`, `dusk`, `kiln`, `fog`, `fuse`, `graphite`, `ledger`, `machine`, `blueprint`, `arcade`, `chalk` |
| `mode` | `light`, `dark`; without it the prototype follows the device |
| `run` | `live`, `needs`, `stopped`, `worker-offline`, `limit`, `budget`, `reseeded` |
| `scenario` | `normal`, `loading`, `empty`, `error`, `offline` |
| `pane` | `overview`, `session`, `changes`, `context` |
| `tab` | `needs`, `others`, `updates` (inbox) |
| `view` | `list`, `board` (issues) |
| `dialog` | `new-issue`, `palette`, `keys`, `project`, `hire`, `pause`, `stop-all`, `move`, `pair`, `signin`, `rule`, `raise`, `limit`, `quit` |
| `arg` | the subject of a dialog: a project key for `hire` and `new-issue` (`dialog=hire&arg=LCH`), a team for `pause` and `move` |
| `chrome=0` | hides the demo bar |

Resize the window under 760 px, or use the browser's device mode, for the phone layout.

What is faked: sending a message is acknowledged after a moment; answers update the inbox count and can be undone for five seconds unless the action is irreversible; pairing accepts any eight-character code; sign-in ends when you say you finished. The data is one fixed scenario, "Gremlet builds Gremlet": five teams in a tree and two projects. Management reports to a person and may hire inside its ranges. Under it, in the Gremlet project (a repository), are Core team, Web team and Core team 2, which Management hired on demand. Launch team is also under it and works in the Launch project (no repository). Three harnesses; three people, two laptops and a server. Steps inside a dialog (the hire steps, the staffing step of Add a project) and a folded branch are not in the address; click through to them.

Where the prototype and ux.md differ, ux.md is the specification: the prototype draws the screens and the main path through each flow, not every state the document describes.

## Changing it

Edit the files in `prototype/src` and run `node docs/design/build.mjs`. Do not edit `prototype/index.html` by hand; it is generated, and committed so that the prototype opens with no build step. The prototype is a design artefact, not product code: it shares token names with `packages/tokens` and nothing else.
