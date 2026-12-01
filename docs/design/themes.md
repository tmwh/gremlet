# Themes

| | |
| - | - |
| Status | Decided by the owner on 2026-12-01: Gremlet has many themes, and a person switches between them. This replaces the choice of one visual direction. The three directions that were proposed are now three of the built-in themes. Soot is the default theme, which the owner confirmed on 2026-12-01 (PRD v1.7, D64, CLI-3). The questions at the end are still open. |
| See them | Open [prototype/index.html](prototype/index.html) and go to Settings, then Appearance (`#/settings/appearance`). The Theme menu in the bar at the top restyles whatever screen is open. |
| Source | [themes.mjs](themes.mjs) holds every built-in theme as data and the rule that completes it. [prototype/src/tokens.css](prototype/src/tokens.css) holds the default theme. |

## What a theme is

A theme is a set of values for the design tokens, and nothing else. Every screen, component and state in [ux.md](ux.md) is the same in every theme.

| A theme sets | Tokens |
| - | - |
| Colour, once for light and once for dark | Every colour token of [handoff.md](handoff.md) section 1: surfaces, text, the accent, borders, the status set, diff colours, the shadow |
| The shape of corners | `radius`. Every corner in the interface is a multiple of it, so a theme with square corners is square everywhere. |
| Type | Four font stacks: `font-sans` (interface), `font-display` (titles and names), `font-prose` (messages and documents), `font-mono` (keys, paths, code) |
| The case of section labels | `label-case` and `label-tracking`: the small headings of the sidebar, the context pane, list groups and ask cards |

A theme never changes the layout, spacing or sizes, the components and their states, the words, the gremlins (their hues are their own and are the same everywhere), or which status a status token stands for.

**Mode** is separate from the theme. Every theme has a light and a dark mode, and a person chooses System, Light or Dark once for all themes.

## The built-in themes

Twelve. The colours are page, text and accent.

| Theme | Character | Light | Dark | Corners | Type |
| - | - | - | - | - | - |
| **Soot** (default) | Near-black and off-white with a faint green cast and one lime accent. The quietest and densest. | `#f3f3ef` `#181a16` `#c6f04a` | `#0f100e` `#ecede8` `#c6f04a` | 8 px | Sans |
| **Tide** | Cool slate with a sky-blue accent. | `#eef2f5` `#14202b` `#5cc8ff` | `#0b1014` `#e4ebf0` `#5cc8ff` | 8 px | Sans |
| **Dusk** | Violet-grey with a soft violet accent. | `#f1f0f7` `#1b1930` `#6f4fe8` | `#100f1a` `#e9e7f5` `#a78bfa` | 10 px | Sans |
| **Kiln** | Warm stone with a turquoise glaze. | `#f4f0ea` `#221d18` `#45d6c4` | `#14110f` `#efe9e2` `#45d6c4` | 10 px | Sans |
| **Fog** | Soft greys with no pure black or white, for long days. | `#e4e6e8` `#20242a` `#2f63d8` | `#1c1f24` `#dfe3e8` `#8db4ff` | 10 px | Sans |
| **Fuse** | Neutral black and white with a hot magenta accent. | `#f4f3f5` `#17161a` `#d81b84` | `#0e0e10` `#ededf0` `#ff5fb7` | 6 px | Sans |
| **Graphite** | Greys only, and true black in the dark. The primary action is ink; colour is kept for status and links. | `#f5f5f5` `#111111` `#111111` | `#000000` `#f0f0f0` `#f0f0f0` | 6 px | Sans |
| **Ledger** | Paper and ink: serif titles and prose, nearly square corners, the primary action in ink. | `#efe8da` `#2a2620` `#2a2620` | `#191613` `#ece3d2` `#ece3d2` | 3 px | Serif titles and prose, a humanist sans for the interface, labels in capitals |
| **Machine room** | Phosphor green on near-black, monospace, hard edges. | `#e9efe4` `#0d2114` `#19e06f` | `#070b08` `#d5f7dc` `#3dff8b` | 0 | Monospace interface and titles, sans prose, labels in capitals |
| **Blueprint** | Drafting blue with pale lines. The primary action is ink in light and white in dark. | `#e9f0fb` `#0f2a5c` `#0f2a5c` | `#0e2148` `#e8f0ff` `#e8f0ff` | 2 px | Monospace titles, labels in capitals |
| **Arcade** | Deep purple with a cyan glow. | `#f3effc` `#1d1038` `#19d3ea` | `#150b2e` `#f3eaff` `#2ee6ff` | 12 px | Sans |
| **Chalk** (high contrast) | Black on white or white on black, with every text at 7:1 or more and stronger borders. | `#ffffff` `#000000` `#0037da` | `#000000` `#ffffff` `#6fe3ff` | 4 px | Sans |

Soot is the default because Gremlet's screens are dense and stay open all day, half their content is code and half is prose, and they must work for people who never write code. Soot is the most neutral of the twelve that still has a colour of its own.

## What a theme chooses and what is derived

Nine of the twelve themes choose a handful of colours per mode, and [themes.mjs](themes.mjs) derives the rest. Soot, Ledger and Machine room have every value set by hand.

| Chosen | Meaning |
| - | - |
| `bg`, `fg` | The page and the text on it |
| `accent`, `accentFg` | The fill of the primary action and its label |
| `tint` | The accent where it is text or a line: links, the focus ring, the working status. It defaults to the accent, darkened or lightened until it can be read. |
| `card`, `popover`, `border`, `input`, `working`, any status colour | Optional. Derived when left out. |

Derived: the card and popover surfaces, `secondary`, `muted`, `accent` (the hover surface) and `inset` as steps between the page and the text; the muted and faint text colours; the border and the field border; the sidebar set; the chart colours, which are the status colours; `destructive`, which is the failed status; the diff colours, which are done and failed.

A derived or chosen text colour that does not reach its contrast on the surfaces it is used on is moved toward the text colour until it does. So a theme cannot be saved with unreadable text. The same rule would serve themes that members make themselves. By a default of PRD v1.5 that the owner has not confirmed, members cannot make their own in the first release, and the format allows it later.

## Contrast

Every built-in theme must pass, in light and in dark, or `node docs/design/build.mjs` stops and names the pair that failed.

| Pair | Needs |
| - | - |
| Text on the page, on cards, popovers and every tinted surface | 4.5:1 |
| Muted and faint text on the page, cards, popovers and chips | 4.5:1 |
| The label of the primary action on its fill | 4.5:1 |
| Links and every status colour, on the page and on cards | 4.5:1 |
| The focus ring and the field border, on the page and on cards | 3:1 |
| All of the above in Chalk | 7:1 for text |

The lowest text contrast of each theme, across both modes:

| Soot | Tide | Dusk | Kiln | Fog | Fuse | Graphite | Ledger | Machine room | Blueprint | Arcade | Chalk |
| - | - | - | - | - | - | - | - | - | - | - | - |
| 4.68 | 4.66 | 4.52 | 4.61 | 4.52 | 4.51 | 4.75 | 4.64 | 4.67 | 4.60 | 4.74 | 7.16 |

One thing is not checked and is a known weakness of five themes: the fill of the primary action against the page in light mode. Soot (1.2:1), Tide (1.7:1), Kiln (1.6:1), Machine room (1.5:1) and Arcade (1.6:1) have a pale, bright accent. The button is identified by its label and its border, as ux.md section 11 says of Soot. The other seven are above 4:1.

## Status colours

Status is never carried by colour alone: every status has its own icon shape and its word (ux.md section 4.1). A theme may still not blur them:

- The accent is also the working colour. It is never a red (failed) or an amber (needs you).
- When the accent shares a hue with another status, the theme moves that status. Tide, Fog and Blueprint have a blue accent and make "waiting" a slate. Dusk has a violet accent and makes "in review" a pink; Arcade, whose page is purple, does the same. Kiln has a turquoise accent and makes "done" a yellower green.
- Machine room keeps one green for working and done, as its direction did. It is the one theme where two statuses share a colour.

## From directions to themes

The three directions were drawn with their own component styles on two screens. As themes they are token values on every screen, which keeps most of their character and drops what was layout:

| | Kept | Dropped |
| - | - | - |
| Ledger | Paper and ink, the serif for titles, names and prose, 3 px corners, the ink primary action, labels in capitals | Names set in the margin beside messages; dotted rules between rows; the italic quotation style of a person's message |
| Machine room | Phosphor green, the monospace interface, square corners, hard offset shadows on popovers, labels in capitals | Larger avatars; offset shadows on buttons and cards; segmented meters; the prompt marks before labels and the run line |

If one of these is wanted back, it should come as a token every theme can set, not as a style one theme owns.

## Adding a theme

1. Add an entry to `THEMES` in [themes.mjs](themes.mjs): an id, a name, one sentence, and the chosen colours for light and for dark. Set the radius, the fonts or the label case only where they differ from Soot.
2. Run `node docs/design/build.mjs`. It fails with the pair that misses its contrast.
3. Open the prototype, pick the theme in Settings, and look at the issue view with a live run, the inbox, the organization chart and Usage in both modes.

## Open

PRD v1.5 (D64, CLI-3) answered one question and set defaults for two. Soot is the default theme, and the owner confirmed it on 2026-12-01 (PRD v1.7). By default the choice is the member's preference, kept on the platform, and follows them to their other devices, and one device can differ; and members cannot make their own themes in the first release. The owner has not confirmed the two defaults.

Whether an organization can set a default for its members, and the colours of code highlighting, are open. The questions are numbers 18 to 22 in [ux.md](ux.md) section 16.
