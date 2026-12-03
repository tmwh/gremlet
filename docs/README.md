# The guides

Everything a person reads, in the order they meet it. The sources of truth are the specification in [docs/m1-specification.md](m1-specification.md) and the [product requirements](product-requirements.md); these pages are how to use what they describe.

## On the day you install it

| Guide | What it covers |
| - | - |
| [Install Gremlet](deploy/install.md) | The platform on one Linux or macOS host with Docker, TLS for a public domain, Tailscale or LAN only, upgrades, a worker, the desktop app, and GitHub. |
| [Your first hour in Gremlet](getting-started.md) | The first administrator and organization, people and roles, a project and its repository, a worker and its harness logins, models, teams, the first issue and its run. |
| [The command line](cli.md) | Signing in from a terminal, the issue commands, the worker commands, personal access tokens, headless use, and what each exit code means. |
| [Deploying on Railway](deploy/railway.md) | The platform image on a container host that provides only `PORT` and `DATABASE_URL`. |
| [deploy/README.md](../deploy/README.md) | Every setting the server reads, the master key, object storage, the Drive quota, and the GitHub App. |

## Running it

| Guide | What it covers |
| - | - |
| [Rules, context and team memory](context.md) | What a rule is, its owners and versions and load modes and sources, what the compiler builds for each agent, and what a team remembers. |
| [Deliverables and their reviews](deliverables.md) | What a run submits, its four kinds and its content states, the reviewer's decision, and the wait each side sees. |
| [Moving a team between workers](moving-teams.md) | The preflight, the staged move, its states, what travels and what stays, and how a move that cannot go ahead is cancelled. |
| [The inbox and notification rules](inbox.md) | What lands in the inbox, what settles a card, what pushes, and web push. |
| [The desktop app and the phone](apps.md) | The Mac app that also runs work, the phone as an installed web app with push, and the two clauses M1 proves only by hand. |
| [Harnesses](harnesses.md) | Claude Code, Codex CLI and oh-my-pi in Gremlet's own terms, the provider a model's name carries, what a login is and where it lives, and what a run does when the harness cannot take the model. |
| [Limits](limits.md) | Budgets, run guards, why a run waits, write caps, approvals, payload sizes, the Drive quota, terminals, and rate limits. |
| [The API and the toolset](api.md) | The conventions every operation shares, the scopes, the errors, the cursors, the catalogue, and the capability map. |
| [Release](release.md) | Tagged releases, the six binary targets, the multi-architecture images, signatures, SBOMs, and the unsigned macOS app. |
| [M1 acceptance](deploy/m1-acceptance.md) | The manual and Mac cases to run by hand on the commit intended for release. |

## What it is built as

| Document | What it covers |
| - | - |
| [Product requirements](product-requirements.md) | What the product is, the requirement rows and their priorities, and the owner's decisions D1 to D72 in section 13.1. |
| [M1 specification](m1-specification.md) | The M1 cut as user stories with acceptance tests, the P0 coverage, the build plan, and the exit. |
| [Architecture](architecture.md) | How it is built, section by section, including the repository layout and technology choices in section 16. |
| [ADRs](adr/README.md) | The decisions behind the architecture, one file each. |
| [Design](design/README.md) | The UX specification, the themes, the prototype and the handoff for the web client. |
| [Research](research/) | What was learned about the harnesses Gremlet drives, and the spikes' results. |

## Writing a guide

A guide names the story or requirement row it serves, so it and the acceptance tests describe the same path. It says what a person does, in the words the screens use, and what happens behind it; every flag, default, cap and screen name is read off the code rather than remembered. The repository is public: no tracker codes, no names or links to the products Gremlet was inspired by, and no platform-domain links. English throughout, and the Markdown is what the repository's own formatter produces, so `pnpm lint` is clean before a pull request opens.
