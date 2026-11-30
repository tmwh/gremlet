# Visual directions

| | |
| - | - |
| Status | Waiting for the owner's choice. The prototype and the handoff are built in direction A; choosing B or C changes tokens and a short list of component styles, not the layout or the flows. |
| See them | [directions/index.html](directions/index.html): the issue view with a live run and the inbox, in all three directions, light and dark, switchable from the bar at the top. |

The three directions share everything in [ux.md](ux.md): the same layout, components, words and gremlins. They differ in colour, type, corner radius, density of decoration and how loud the gremlins are. Each is defined as a set of token values over the same token names, so a direction is a theme, not a redesign. B and C are written as overrides of A in [directions/skins.css](directions/skins.css).

## A · Soot (recommended)

Near-black and off-white neutrals with a faint green cast, one acid-lime accent, a geometric sans for everything and a monospace for keys, paths and figures.

| | Light | Dark |
| - | - | - |
| Page / card | `#f3f3ef` / `#ffffff` | `#0f100e` / `#161815` |
| Text | `#181a16` | `#ecede8` |
| Accent (primary) | `#c6f04a` with `#161b06` text | the same |
| Radius | 8 px | 8 px |
| Type | Inter; JetBrains Mono | the same |

- **Character.** A quiet instrument panel. The interface recedes; the only saturated things on screen are the accent (one primary action, the working state) and the gremlins.
- **For it.** The densest and calmest of the three, so long conversations and tables read well. The lime gives Gremlet a colour of its own. Dark is the native theme and light is a true equal. Status colours have the most room, because the chrome has no colour of its own.
- **Against it.** Lime on white is weak as a fill: in the light theme the primary button relies on its dark label and wants a border (see the accessibility section of ux.md). A neutral interface depends on the gremlins and the copy for personality.

## B · Ledger

Warm paper and ink, a serif for titles and names, hairline rules, nearly square corners, the primary action in ink rather than a colour.

- **Character.** The well-kept record book of a small company. Emphasises that Gremlet is about work and accountability.
- **For it.** The most distinctive at first sight and the most editorial. Reads well on documents and work that is not code. No accent colour to fail contrast.
- **Against it.** The serif costs density in lists and the sidebar and sits oddly next to code and diffs, which are half of what the product shows. With no accent, "working" and the primary action lose their signal and the status colours have to carry more. Paper tones make a weaker dark theme.

## C · Machine room

Phosphor green on near-black, hard square corners, monospace headings, segmented meters, larger and brighter gremlins.

- **Character.** The inside of the machine the gremlins live in. Takes the mascot literally.
- **For it.** The strongest identity and the most fun; the gremlins are at home. Screenshots are recognisable at once.
- **Against it.** Tiring over a working day, and monospace headings slow reading. It tells a manager or a writer that this is a tool for programmers, which the product denies (PRD section 8.17). The light theme is a compromise. Green as the brand colour collides with green as "done" and "added".

## Recommendation

**A.** Gremlet's screens are dense and stay open all day, half their content is code and half is prose, and they must work for people who never write code. A is the only direction neutral enough for all three that still has a colour of its own. B's serif can be borrowed inside A for one place, rendered documents in deliverables, without adopting it for the interface. C's energy belongs in the public site, the empty states and the gremlins themselves, which A keeps.

## What changes with the choice

| | A | B | C |
| - | - | - | - |
| Token values (colour, radius, fonts) | as in handoff.md | from `skins.css`, block B | from `skins.css`, block C |
| Component overrides | none | titles and names in the display font; ink primary button; hairline separators | square corners; uppercase mono section labels; segmented meters; larger avatars |
| Fonts to ship | Inter Variable, JetBrains Mono | a serif with a licence to embed, plus the two of A | JetBrains Mono, and Inter for prose |
| Layout, flows, copy, gremlin generator | unchanged | unchanged | unchanged |

A mix is possible and cheap as long as it is expressed in tokens: for example A with C's corners, or A with a different accent. An accent must keep 4.5:1 for its label and should not be a green or a red, which are taken by status.
