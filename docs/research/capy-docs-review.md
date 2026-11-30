# Capy documentation review: product gaps and interface patterns for Gremlet

| | |
| - | - |
| Author | GREM-11 (research thread) |
| Date | 2026-11-30 |
| Scope | Every page of docs.capy.ai (guides, integrations, cloud credentials, admin, FAQ, troubleshooting, and the API reference with its endpoint pages). The local copy was compared with the live page index (llms.txt, 49 entries): no page was missing. The 212 schema pages were not read one by one; endpoint pages were clear enough, and where a field shape lives only in a schema (the structure of a conversation's pending ask, the trigger kinds) this review says so. |
| Compared against | PRD v1.2 (D1-D54) and the architecture document on master at 0870269 |
| Status | For the owner to decide. Nothing in the PRD, the architecture, the ADRs or the code was changed. |

## 1. How to read this document

Capy is a hosted product built around "threads"; Gremlet is a self-hosted platform built around teams, issues, runs and workers. This review translates each idea into Gremlet's terms and does not adopt Capy's vocabulary. Behaviour is described in our own words from public documentation (clean-room, PRD 2.4); no text, names, icons or layout were copied. Every row cites the docs page it rests on; where the docs are silent the row says so. The pages are cited as URLs under https://docs.capy.ai/.

Verdicts: **covered** (a Gremlet requirement or decision already says it), **adopt** (with a priority and one sentence of reasoning), **not applicable** (with the reason). Priorities follow the PRD: P0 ships in the MVP (M1), P1 by v1.0, P2 later. A "covered" verdict says the idea exists in the PRD, not that the PRD's wording is as detailed as the docs; where the detail matters it is named.

## 2. Summary

- Gremlet's PRD already contains almost every large idea in Capy's product: steering, wake events, subagents, a lead with a digest, PR ownership, review agent, automations, drive, rules and skills, secrets, MCP, device pairing and migration, a public API with streaming. The gaps are mostly in the small behaviours that make those ideas usable, not in the big features.
- The strongest finds are small specifications that cost little and prevent rework: a pending-message strip with receipts for steer and queue, "needs you" as a flag independent of status, one ask card with a fixed set of kinds, per-event wake policy, human-readable issue keys in the PRD (the schema already has them), server-side read markers, the pairing-page details that defeat phishing, the "what travels" statement when work moves between workers, and idempotency and error conventions in the API.
- Capy's docs are silent on several areas the owner asked about: a generic catalogue of ask kinds, a terminal request card, mobile layouts, notification event matrices, and what the agent's own tools are (the API pages describe the external interface; the agent-side abilities are inferable only from the guide pages). Those are marked "docs silent" and are not guessed.
- Not applicable by nature: machine sizes, sleep and billing, plans and credits, hosted compliance, cloud phones, Slack, Telegram, the tracker integration (Gremlet is the tracker), and anything that needs a hosted OIDC issuer or a managed GitHub App for all customers.
- Section 6 holds 25 ranked proposals for the owner. The five that matter most: the ask and attention model (proposal 1), delivery receipts and a pending strip for messages (proposal 2), per-event wake policy (proposal 3), service identities and run-as recheck with API conventions (proposal 4), and degraded-not-dead setup with repository-owned configuration (proposal 5).

## 3. Feature inventory by area

Columns: what Capy does, the docs page, what covers it in Gremlet's PRD v1.2 ("silent" means the PRD does not mention it), and the verdict.

### 1. Messaging and steering

| Capy capability (own words) | Page | Gremlet coverage | Verdict |
| - | - | - | - |
| Three delivery modes to a busy agent: steer (next step), interrupt (cut now), queue (after the work); all equal at rest; keys remappable | https://docs.capy.ai/threads, https://docs.capy.ai/async-work | RUN-5 (steer, interrupt P0; queue P1), TEAM-16 | covered |
| Separate Stop control halts the agent without sending text | https://docs.capy.ai/threads | RUN-11 | covered |
| Pending steered or queued messages shown above the composer with send now, discard, pull back to editor | https://docs.capy.ai/threads | RUN-5 does not describe a pending strip | adopt P0: it is the only way a person trusts steering; small UI cost |
| Queued-message receipt that can be cancelled or promoted; outcome may be "too late" | https://docs.capy.ai/api-reference/messages/cancel-queued-message, https://docs.capy.ai/api-reference/messages/send-queued-message-now | missing | adopt P1: needed once queue exists; define the too-late outcome up front |
| Edit a sent message; agent continues from the edit; original kept as a switchable version; workspace not rewound and agent told so | https://docs.capy.ai/threads, https://docs.capy.ai/faq, https://docs.capy.ai/api-reference/messages/list-message-versions | missing | adopt P2: nice for correcting typos in a long issue; needs transcript branching |
| Dictation with accept/discard and whole-dictation undo; attachments delivered onto the agent's machine | https://docs.capy.ai/threads | MOB-2 (voice, attachments) | covered for mobile; adopt P1 for the desktop/web composer |
| Message directives (model, effort, delivery, placement) parsed from the text and stripped before the agent sees them | https://docs.capy.ai/integrations/slack | missing | adopt P2: composer chips are better than text flags for Gremlet; the rule "never guess on ambiguity" is the part to keep |
| Clients that must wait for an answer open the stream after sending and it closes when the run settles (no polling) | https://docs.capy.ai/api-reference/streaming | API-2 (SSE with cursor) | adopt P1: add a run-scoped stream mode and a CLI send --wait (CMD-2) |

### 2. Status, attention and inbox

| Capy capability (own words) | Page | Gremlet coverage | Verdict |
| - | - | - | - |
| Status is derived: working, waiting, failed, idle (with idle age); never hand-set | https://docs.capy.ai/threads | RUN-8 outcomes; ISS-8 statuses | covered |
| "Needs you" is a flag separate from status; a conversation can wait on CI and need the person; cleared by reply or completion | https://docs.capy.ai/threads | ISS-8 has "needs you" as a status; no flag on teams or runs | adopt P0: keep the issue status, add the flag on team and run so a waiting team can still show an open ask |
| Waiting line names the exact event with links; activity bar lists each watch with stop watching | https://docs.capy.ai/async-work | RUN-9 (waiting), RUN-8 (names what it waits on) | adopt P1: per-watch cancel is not specified |
| Row anatomy: bold unread, mention badge, status icon or idle age, deliverable line (PR failing, ready) | https://docs.capy.ai/threads | NTF-1 inbox, no row spec | adopt P1: spec in the design brief |
| Unread markers per member by event id; mark read and unread | https://docs.capy.ai/api-reference/threads/mark-thread-read | missing | adopt P0: an inbox needs read state on the server for multi-client sync (CLI-1); cheap |
| Subscribe or unsubscribe a conversation, join and leave, take over | https://docs.capy.ai/api-reference/threads/subscribe-to-thread, https://docs.capy.ai/api-reference/threads/take-over-thread | ISS-11 (several people), D29 (takeover) | covered for takeover; adopt P1 for subscribe (follow an issue without owning it) |
| Per-event wake policy: React, Keep as context, Ignore for human feedback, CI, conflicts, each review bot; org default and personal override | https://docs.capy.ai/async-work, https://docs.capy.ai/pull-requests | RUN-2 lists triggers, not per-event policy | adopt P1: avoids noisy runs, esp. bots; one table per team |
| Merge and conflict events wake only when a person wrote recently (default 3 days); archived work never wakes; failing check wakes at once, passes batched | https://docs.capy.ai/pull-requests, https://docs.capy.ai/async-work | RUN-2, GIT-3 silent on age and batching | adopt P1: prevents agents resurrecting old issues |

### 3. Organising work

| Capy capability (own words) | Page | Gremlet coverage | Verdict |
| - | - | - | - |
| Pins (private) and flat folders (private or shared, item in several); tags (org-wide, coloured, max 20) | https://docs.capy.ai/threads | ISS-1 labels; no folders or pins | adopt P1: pins and shared folders for issues and teams; labels already cover tags |
| Saved named filter views; sort, group (by project), filter; bulk actions with range select and undo; hidden automation runs and archived by default | https://docs.capy.ai/threads | ISS-2 (saved views) | covered for saved views; adopt P1 for bulk with undo and default-hidden routine issues |
| Command palette over titles, codes, messages (not tool output), PRs, automations and settings; Tab turns text into a new item | https://docs.capy.ai/threads | CLI-3 (palette P1), ISS-12 (search P1), ISS-10 | adopt P0 for "create from the palette"; the rest as planned |
| Item code = project prefix plus number, editable prefix, opens even when archived; API addresses issues by code | https://docs.capy.ai/projects, https://docs.capy.ai/api-reference/issues/get-issue-prefix | PRD silent; the architecture schema already has issue_prefix and next_issue_number on the organization | adopt P0: state the key in ISS-1 so every surface (CLI, comments, commits) uses it; documentation only |
| Margin ticks, one per human message, hover preview, click to jump | https://docs.capy.ai/threads | RUN-14 (link to a moment in a session) | adopt P2 |
| Archive means dormant: keeps organisation, leaves PRs, events become context only, a person's message revives; Unarchive without a run | https://docs.capy.ai/threads, https://docs.capy.ai/async-work | ISS-12 (archive, restore) | adopt P1: define wake behaviour of closed issues |
| Auto titles (about 50 chars) with org and user instructions and a regenerate trigger setting | https://docs.capy.ai/threads | TEAM-15 (titled automatically) | covered; titling instructions P2 |
| Keyboard jumps to first nine items, configurable shortcuts shared by web and desktop | https://docs.capy.ai/threads | CLI-3 | covered |
| Editable bottom bar of surfaces, hideable into a More menu | https://docs.capy.ai/threads | silent | not applicable: layout detail for the designer |
| File viewer: markdown with diagrams, sheets, sandboxed HTML, images with pan and zoom, PDF, audio and video, 3D, source toggle; first 2 MB of large text | https://docs.capy.ai/threads | DRV-3, NCW-8, NCW-9 | covered |
| Tools tab: shell, in-app browser, diffs, files, PR and subagent tabs | https://docs.capy.ai/threads | RUN-12 | covered |

### 4. Agents, subagents and the lead

| Capy capability (own words) | Page | Gremlet coverage | Verdict |
| - | - | - | - |
| Subagents: child agents, up to 3 levels, addressed by position, own conversation and usually own machine; results return as a final summary | https://docs.capy.ai/subagents | TEAM-2/3, AGT-18; the harness runs subagents natively | covered (roster is configured, not spawned freely) |
| Draft subagents (title and prompt, inert) edited then started in dependency order | https://docs.capy.ai/subagents | ISS-6 sub-issues | adopt P2: lead creates sub-issues as drafts before dispatch |
| Per-child placement: shared tree for read-only work, fresh checkout for writers; result echoes machine | https://docs.capy.ai/subagents | RUN-7 (sub-issue shares or gets own workspace) | covered; echo of worker and workspace on each sub-issue is P2 |
| Parallel versus stacked work; blocked child surfaces a question to the parent, who answers, asks the person, or escalates | https://docs.capy.ai/subagents | ISS-6, TEAM-6 | covered |
| Per-subagent model; inherits the parent's | https://docs.capy.ai/subagents, https://docs.capy.ai/models-and-pricing | AGT-6, TEAM-3 | covered |
| Subagent states: draft, working or waiting, idle, done, failed; read-only API | https://docs.capy.ai/subagents, https://docs.capy.ai/api-reference/subagents/get-subagent | RUN-10, D38 | covered |
| Long-lived lead that directs a crew and keeps a digest (needs you, new, in progress) rewritten on state change; replying acts on it | https://docs.capy.ai/captains | TEAM-12 digest P1, team lead | covered (digest P1); also see proposal on an org-level needs-you view |
| Lead's own files: rules for the crew read every turn, plan, reports, handoffs; readable through the API with a size cap | https://docs.capy.ai/captains, https://docs.capy.ai/api-reference/captains/get-captain-digest | CTX-11/12 team memory; DRV-1 team Drive | covered |
| Crew membership: thread joins by start, drag, bulk action; one crew at a time; adding can change visibility and then needs an explicit confirm | https://docs.capy.ai/captains, https://docs.capy.ai/api-reference/captains/add-crew | TEAM-6 reporting lines | covered; the confirm-the-consequence pattern is adopted in the UX catalogue |
| Promote a conversation to a lead, demote, create a lead by asking an agent | https://docs.capy.ai/captains | ORG-1 | not applicable: Gremlet teams are hired, not promoted |
| Side chat (same machine, no report-back) and fork (fresh machine, optionally summarised) | https://docs.capy.ai/async-work | missing | adopt P2: ask a question about an issue without steering the run; fork into a new issue with a summary |
| Agent reads another conversation (owner, status, PRs, subagents, history, search, export) without waking it; messaging is explicit and arrives as a steer | https://docs.capy.ai/async-work | TEAM-5 (teams talk through issues); toolset reads issues | adopt P1: read-only access to another issue's session via the toolset, honouring visibility |
| Plan-first is a convention in a prompt or standing rule, not a mode | https://docs.capy.ai/async-work, https://docs.capy.ai/faq | GOV-3 approval gates | covered; a plan-approval rule can be a template rule (P2) |
| Agent can archive conversations on a natural-language request | https://docs.capy.ai/threads | MCP-1 | covered by the toolset |

### 5. Pull requests and review

| Capy capability (own words) | Page | Gremlet coverage | Verdict |
| - | - | - | - |
| Agent opens PRs to the start branch, never pushes to base or release branches, configurable branch prefix, draft or ready default | https://docs.capy.ai/pull-requests | GIT-2, GOV-5, D10 | covered; add branch prefix and draft default as per-project settings (P1) |
| PR page found by URL, repo#number, branch or title; Chat opens the owning conversation; owner = last pusher; person-opened PRs unowned until push or mention | https://docs.capy.ai/pull-requests | GIT-3, GIT-4, GIT-5 | covered; ownership rule "last pusher" is worth recording (P1) |
| Merge menu: squash, merge commit, rebase, update branch, auto-merge, blocked reasons, force-merge with own rights, actions posted as the connected account | https://docs.capy.ai/pull-requests | MOB-3 (merge from phone), GOV-5 | adopt P1: blocked reason in the control |
| Native stacks versus base-branch stacks | https://docs.capy.ai/pull-requests | GIT-7 (P2) | covered (P2) |
| Ready-for-review as a separate state from draft; repositories without CI show waiting on checks and wake after about 30 minutes of no check | https://docs.capy.ai/pull-requests | ISS-7 | adopt P2 |
| Review agent: reads the diff in a real checkout at the exact head, inline findings with scenario, category, severity, confidence, file and line; notes separate; once or every push; posting threshold | https://docs.capy.ai/review | GIT-6 (P2) | covered (P2); see proposal to pull the findings data model forward |
| Triage states open, resolved, irrelevant; owner triages automatically and fixes high severity before reporting ready; later reviews carry state forward and never re-raise irrelevant | https://docs.capy.ai/review | GIT-6 mentions triage state | adopt P1 for the data model and triage UI (also serves human review comments) |
| Review rules (scoped by repository and path) and filters (skip PRs by condition or ignore paths) | https://docs.capy.ai/api-reference/reviewrules/list-review-rules, https://docs.capy.ai/api-reference/reviewfilters/list-rules | CTX rules could carry review guidance | adopt P2 with GIT-6 |
| Preview deployment button on the PR with ranked link choice and folded build state | https://docs.capy.ai/integrations/vercel | silent | adopt P2: generic preview link on the deliverable |
| Review credits and effort tiers | https://docs.capy.ai/review | n/a | not applicable: billing for a hosted service |

### 6. Workers, machines and moving work

| Capy capability (own words) | Page | Gremlet coverage | Verdict |
| - | - | - | - |
| Cloud microVM per conversation with size ladder, sleep and wake, memory hard limit, preinstalled toolchains, no SSH | https://docs.capy.ai/machines | workers are the owner's machines | not applicable: hosted cloud; the lessons (disk survives sleep, processes do not; memory is a hard limit) go into WRK-7 docs |
| Concurrency caps with a wait-then-visible-failure when a machine cannot start | https://docs.capy.ai/machines | WRK-7, WRK-8 | covered; show the failure with usage (P1) |
| Keep-awake control with visible end time; idle sleep; stray dev servers do not hold awake | https://docs.capy.ai/machines | desktop: keep awake (see below) | not applicable for cloud; the desktop setting is adopted below |
| Background commands with explicit timeout (max 6 h), must be waited on; save outputs to Drive or git | https://docs.capy.ai/machines, https://docs.capy.ai/async-work | RUN-9, WRK-14 | covered; document the convention for harness runs |
| Previews: titled link per exposed port, listed under Exposed apps; URL works as a password while awake | https://docs.capy.ai/machines | WRK-16 | covered; use authenticated previews |
| Screen-only machine kinds (a phone) attached to a conversation: screen reading, taps, live view with the person able to drive | https://docs.capy.ai/cloud-phones | WRK-21 (P2), WRK-15 | not applicable now (hosted partner service); the abstraction of a machine kind with only a screen is noted for WRK-15/21 |
| Desktop app pairs the computer as a device on sign-in; macOS, Windows, Linux installers | https://docs.capy.ai/desktop | DSK-1, DSK-2, WRK-20 | covered |
| Machine and checkout picker: new worktree (default), existing worktree, current checkout; scan a folder to link clones by remote | https://docs.capy.ai/desktop | WRK-20 (existing checkout P1), WRK-6 | adopt P1: folder scan and the safe default |
| Per-device settings: keep awake while agents run, who may run work, stay online when the window closes, checkpoint switches | https://docs.capy.ai/desktop | DSK-2 (tray), D34 | adopt P1: keep-awake and access mode on the worker page |
| Personal versus shared device; approve or deny requests from elsewhere; always allow; admin can revoke | https://docs.capy.ai/admin/security | WRK-20 (sharing P1), IAM-7 | adopt P1: approval prompt on a personal worker is the safety net for sharing |
| Offline device: work waits up to 24 hours then resumes on reconnect | https://docs.capy.ai/desktop, https://docs.capy.ai/faq | WRK-10 | covered |
| Move work: ends the turn, continues with a note; carries commits (unpushed too), dirty files, workspace files; leaves ignored files, large untracked files, outside files, processes; refused mid-merge or when sharing the source | https://docs.capy.ai/desktop | WRK-12, WRK-11 | adopt P0 for the "what travels" statement and named refusals; small |
| Continuous cloud checkpoint of uncommitted work enabling agent-initiated moves | https://docs.capy.ai/desktop, https://docs.capy.ai/admin/security | WRK-11 | covered |
| Headless dock: install script checks checksum and signature, refuses root, user-level; pairing by link, QR and code with hostname display and an I-am-setting-this-up tick; status, doctor, verify; one device per user per machine; revoke forces re-pair | https://docs.capy.ai/dock | WRK-1, WRK-3, WRK-19, CMD-1 | adopt P0 for the pairing-page details (anti-phishing); doctor P1 as planned |
| Guidance: use a dedicated account on a shared server because agents hold that user's permissions; linked folder is not a sandbox | https://docs.capy.ai/dock, https://docs.capy.ai/admin/security | D34, WRK-6 | covered; repeat in the pairing screen |
| Tailscale join of cloud machines as ephemeral tagged nodes | https://docs.capy.ai/integrations/tailscale | INT-6 (documented, not built) | not applicable: workers already live on the owner's network |
| Cloud credential federation: per-project OIDC tokens with claims for organisation, project, conversation, machine, user; one-hour lifetime; wizard per cloud with Verify; revocation at three levels | https://docs.capy.ai/cloud-credentials, https://docs.capy.ai/cloud-credentials/aws | SEC-3 (P2) | covered (P2); wizard and revocation-levels pages are the model |

### 7. Projects, environment and secrets

| Capy capability (own words) | Page | Gremlet coverage | Verdict |
| - | - | - | - |
| Project: ordered repository list with base branches, environment, variables, snapshots, automations; repoless projects allowed | https://docs.capy.ai/projects | Project concept, NCW-1 | covered |
| Primary versus lazy repositories; auto one-sentence repo descriptions; lazy repos cloned on demand | https://docs.capy.ai/projects | silent | adopt P1: fits CTX-9 (teams that read code on demand) and multi-repo projects |
| Visibility shared by default, private opt-in; private projects, conversations and leads; service users with all or listed projects | https://docs.capy.ai/projects, https://docs.capy.ai/admin/security | IAM-4 | covered |
| Items cannot move between projects; start new and reference the old | https://docs.capy.ai/projects, https://docs.capy.ai/faq | silent | adopt P2: decide explicitly whether an issue can change project (Gremlet is better placed to allow it) |
| Environment: initialize, refresh, startup entries, named commands, size | https://docs.capy.ai/environment | WRK-13 (P1) | covered |
| Degraded not dead: failed setup still boots with a warning naming repo and phase; agent can repair | https://docs.capy.ai/environment, https://docs.capy.ai/troubleshooting | silent | adopt P1 |
| Post-boot note to the agent on which entries came up, listening or not ready; agent sees names only, not variable values | https://docs.capy.ai/environment | silent | adopt P1 |
| Setup as a file in the repository: app shows it read-only, agent tool refuses to edit it, push saves a new version, branch test build never activates; versions with rollback | https://docs.capy.ai/environment | CTX-10 (rules in repo); setup silent | adopt P1: same ownership model as .gremlet/rules |
| Snapshots with hourly rebuild check, scrub-and-verify of variables, disk tiers | https://docs.capy.ai/environment | WRK-13 (cached snapshots) | covered in part; tiers and billing are not applicable |
| Secrets: encrypted at rest, three scopes with precedence (shared, personal, thread), set only in the app, injected at boot, names only visible to the agent, reveal-one-value for authorised members | https://docs.capy.ai/secrets | SEC-1 (org, project, member, issue) | covered; add explicit precedence and write-only issue scope |
| Honest statement that printed secrets are not masked and appear in transcripts; advice to scope and revoke | https://docs.capy.ai/secrets, https://docs.capy.ai/admin/security | SEC-2 plans scrubbing (P1) | adopt P0 as a documentation and UI notice until SEC-2 ships |
| Credential broker: git credentials never placed on the machine | https://docs.capy.ai/secrets, https://docs.capy.ai/integrations/github | ADR-0027 (git credentials) | covered |

### 8. Drive, instructions and skills

| Capy capability (own words) | Page | Gremlet coverage | Verdict |
| - | - | - | - |
| Drive scopes (organisation, project, personal, per-lead, automation state); automatic saves; browser with upload, edit, delete; history with authoring conversation and restore-as-new-version; full-drive card | https://docs.capy.ai/drive | DRV-1, DRV-3 | covered; history with authoring run and the full card are adopt P1 |
| Share links for a file at three visibility levels | https://docs.capy.ai/admin/security, https://docs.capy.ai/drive | DRV-2 (P2) | covered (P2) |
| Storage limits per plan; file size limit; history retention | https://docs.capy.ai/drive | silent | adopt P2 as operator-set quota with the same full card; plan tiers are not applicable |
| Root instruction file at organisation or personal scope; repository root file; nested files loaded lazily on first touch; glob rules with frontmatter; shared context budget with truncation marker | https://docs.capy.ai/instructions | CTX-1 to CTX-10 | covered; budget meter and truncation marker are adopt P1 (CTX-16) |
| Placement guide and anti-patterns for instruction authors | https://docs.capy.ai/instructions | silent | adopt P2: ship as docs |
| Skills: folder with described entry file, loaded by description; explicit trigger character with picker and sources; precedence repository over drive over built-in over plugin | https://docs.capy.ai/skills | CTX-15, AGT-12 | covered; picker with source badges is adopt P1 |
| Built-in skills (deck, page, prototype, spreadsheets, setup) | https://docs.capy.ai/skills | templates ORG-2 | not applicable as listed; a setup skill is covered by the environment proposal |

### 9. Automations

| Capy capability (own words) | Page | Gremlet coverage | Verdict |
| - | - | - | - |
| Stored prompt owned by a project with 1 to 20 triggers: schedule, repository events, webhook, manual | https://docs.capy.ai/automations | AUT-1, AUT-2 | covered |
| Cron with timezone; defined daylight-saving behaviour; missed runs coalesce; minimum interval 5 minutes | https://docs.capy.ai/automations | AUT-2 | adopt P1: write the DST and missed-run rules into the spec |
| Run-when gate: a plain-language condition judged by a cheap model per event | https://docs.capy.ai/automations | missing | adopt P2 |
| Pinned or unpinned model; new conversation per run or one standing conversation | https://docs.capy.ai/automations | AUT-3 (new issue or comment on standing one) | covered |
| Explicit run-as identity, service identity recommended, eligibility rechecked every run, departing person disables the automation with a stated reason | https://docs.capy.ai/automations | AUT-1 (run-as member) | adopt P1: add the recheck and disable-with-reason |
| Per-day cap with a visible skipped run | https://docs.capy.ai/automations | missing | adopt P1: cheap guard against runaway webhooks |
| Webhook URL is the credential, shown once, rotatable; idempotency header; 256 KB cap; body delivered as untrusted data; precise response codes | https://docs.capy.ai/automations, https://docs.capy.ai/api-reference/automations/rotate-automation-webhook-url | AUT-2 | adopt P1: spec the contract |
| Webhook batching with list, flush and cancel of collecting batches | https://docs.capy.ai/api-reference/automations/list-batches | AUT-5 (P2) | covered (P2) |
| Enable, disable, manual trigger regardless of state, soft delete and restore, runs list with failure reasons, cancel a queued run | https://docs.capy.ai/api-reference/automations/trigger-automation | AUT-4 | covered; add runs list and cancel-queued (P1) |
| Slack burst grouping | https://docs.capy.ai/automations | n/a | not applicable: chat channel |

### 10. Integrations

| Capy capability (own words) | Page | Gremlet coverage | Verdict |
| - | - | - | - |
| GitHub App with org-level install, personal account link, author-mode matrix (you, you plus bot co-author, bot plus you, bot), commit email, signed commits with managed key, branch prefix | https://docs.capy.ai/integrations/github | GIT-1, GIT-2 (authorship configurable) | covered; author-mode matrix as the settings UI and signing are adopt P1 |
| Agent announces which identity it will commit as before the first commit | https://docs.capy.ai/integrations/github | silent | adopt P2 |
| Mention the agent in a PR comment to route to the owning conversation; a review trigger comment; acknowledgement reaction | https://docs.capy.ai/integrations/github | GIT-5 | covered |
| Read-only dependency credential for private fetch-only repositories | https://docs.capy.ai/integrations/github | ADR-0027 | adopt P2 |
| Tracker delegation: assigning creates a session; plain comments do nothing; routing fails closed with a visible error; activity projected as short thoughts, persistent responses, selection prompts | https://docs.capy.ai/integrations/linear | INT-3 (P2); Gremlet is the tracker | not applicable as an integration; fail-closed routing is adopted (UX catalogue), delegate-equals-assign is already ISS-4 |
| MCP servers: remote or stdio, org or personal, all projects or one, per-member sign-in mode, status vocabulary with Test, import from other harnesses' config, hide individual tools | https://docs.capy.ai/integrations/mcp | AGT-13 (P1) | covered; the status vocabulary, Test button and import are adopt P1 |
| Plugins: tools plus skills, marketplace, git source, update that widens privilege pauses for review, rollback, warnings list for unreadable parts | https://docs.capy.ai/integrations/plugins | INT-4 (P2) | covered (P2); adopt the review-on-widening rule from day one |
| Slack: mention, DM, thread controls, directives, PR cards, scopes table | https://docs.capy.ai/integrations/slack | INT-1 (P2); D14 | not applicable: owner decision D14 (no chat channels); the control semantics (stop, archive, mute, aside) are carried to issue comments |
| Telegram or Discord | https://docs.capy.ai/integrations/slack | INT-2 | not applicable (D14) |

### 11. Models, accounts and limits

| Capy capability (own words) | Page | Gremlet coverage | Verdict |
| - | - | - | - |
| Connections ordered owner's, then organisation's, then paid credits; subscriptions, gateways, keys, custom compatible endpoint; Check access lists models | https://docs.capy.ai/models-and-pricing | AGT-4, AGT-10, D11 | covered (no paid-credit tier) |
| Run-out behaviour: ask, ask before paid, keep going; work moves with a note and returns when healthy; a stop card with wait or use that only the owner may answer | https://docs.capy.ai/models-and-pricing | AGT-10 describes routing, not the card | adopt P0: UI for an existing P0 requirement |
| Model picker shows the route per model; usage lists not-charged usage separately | https://docs.capy.ai/models-and-pricing | AGT-9 | adopt P1 |
| Organisation controls: members connect their own, pin to one key, turn a model off (pinned automations fail visibly), compaction threshold, exclude a vendor from paid credits | https://docs.capy.ai/models-and-pricing | GOV-11 (similar switch) | adopt P1: model allow and deny list per organisation |
| Fast mode toggle and reasoning effort with explicit errors when unsupported; no silent fallback | https://docs.capy.ai/models-and-pricing, https://docs.capy.ai/api-reference/models/list-models | AGT-6 | covered; "no silent fallback" belongs in the spec |
| Pricing tables, plans, credit balance, auto-reload, ads-supported models | https://docs.capy.ai/models-and-pricing, https://docs.capy.ai/admin/billing | n/a | not applicable: Gremlet does not charge (PRD 3.2) |

### 12. Admin, security and identity

| Capy capability (own words) | Page | Gremlet coverage | Verdict |
| - | - | - | - |
| Roles owner, admin, member; email invites; domain join; service users | https://docs.capy.ai/admin/members | IAM-2, API-3 | covered; domain join is P2 |
| SSO: provider guides, DNS-verified domain, draft then waiting for a test sign-in then active, require-SSO guard, rotating certificates, passkey step | https://docs.capy.ai/admin/single-sign-on | IAM-5 (P2), IAM-6 | covered (P2); the lock-out guard is adopt P2 |
| Visibility model shared or private with admin metadata-only view; slash commands to flip visibility | https://docs.capy.ai/admin/security | IAM-4 | covered; metadata-only admin view P2 |
| Data lifecycle: soft delete restorable, hard delete on request; who may delete | https://docs.capy.ai/admin/security | GOV-6 | adopt P2: write the policy for the operator guide |
| Published permission table with a reason for each, including permissions granted but unused | https://docs.capy.ai/admin/security | silent | adopt P1: doc for the GitHub App manifest |
| Compliance statements, egress addresses, data location, telemetry | https://docs.capy.ai/admin/security | PRD 10 (no telemetry by default) | not applicable: hosted-service compliance; Gremlet states self-hosted data handling |
| Usage page by member, model, conversation; billed versus own-subscription split; cost in the header | https://docs.capy.ai/admin/billing, https://docs.capy.ai/api-reference/usage/get-usage-report | GOV-8 (P1), AGT-9 | covered |
| Troubleshooting as symptom to fix with anchors; reference code to quote when asking for help | https://docs.capy.ai/troubleshooting, https://docs.capy.ai/support | silent | adopt P2 |
| In-app chat, email, community channels | https://docs.capy.ai/support | n/a | not applicable |

## 4. API and toolset comparison

Gremlet's API and toolset are generated from one operation registry (ADR-0005, PRD MCP-6, `api/tools.json`); principle 7 says every client uses the public API. The table lists what Capy's public API exposes and what Gremlet should also expose. "Operation" means one entry in the registry, which becomes a REST route, an MCP tool and a CLI command at once (CMD-2).

### 4.1 Public API conventions

| Capy convention | Page | What Gremlet should do |
| - | - | - |
| One versioned prefix, additive changes within a version, OpenAPI published and endpoint docs generated from it | https://docs.capy.ai/api-reference/overview, https://docs.capy.ai/api-reference/migration | Already API-1 and architecture 9.6; keep `api/openapi.json` as the single source |
| Bearer keys scoped to one organisation, shown once, digest stored, optional expiry fixed at creation, no rotate verb (mint new, revoke old), keys cannot mint keys | https://docs.capy.ai/api-reference/authentication | Adopt for API-3 (P1): keys minted only in the app, never by a key |
| A key names a principal (person or service user) and the principal is resolved on every request, so removing a person or disabling a service user stops the keys at once | https://docs.capy.ai/api-reference/authentication | Adopt (P1): matches MCP-4 (principal on every call) and AGT-17 |
| Service users with role (read-only, read-write, admin), project allowlist, optional monthly spend cap checked before new billable work | https://docs.capy.ai/api-reference/authentication | Adopt (P1) in API-3: spend cap in tokens or run time, not currency |
| No per-key scopes; authority is principal role plus project access | https://docs.capy.ai/api-reference/authentication | Gremlet could do better with per-key scopes for integrators; P2 |
| Tagged JSON errors (match on a tag and the status, not the prose); out-of-reach resources answer exactly like nonexistent ones; a uniform 401 | https://docs.capy.ai/api-reference/overview | Covered: the architecture serves RFC 9457 problem documents with a stable code (API-5), and its cross-organisation test already asserts not-found for foreign identifiers; adopt (P1) the same rule for resources a member may not see inside one organisation |
| 429 with a retry-after header and the same value in the body; streams have separate limits | https://docs.capy.ai/api-reference/overview | Covered by API-5 (rate limits); write the header contract |
| Caller-minted request id on creates (replays converge on the same resource), client key on message send (replay returns the first id marked deduped) | https://docs.capy.ai/api-reference/overview, https://docs.capy.ai/api-reference/messages/send-message | Adopt (P0 for comments and message send, P1 for the rest) in API-4: mobile and flaky links retry |
| Cursor pagination; list bodies carry items and a cursor; transcript lists page both directions | https://docs.capy.ai/api-reference/overview | Covered by API-5; one cursor parameter name for every list (Capy's differ by list and its docs call that out) |
| Server-sent events with resume from the last event id, event ids that never expire, frames for in-progress output replaced by committed rows, "dropped" outcome for a slow reader, key re-verified every 15 seconds, separate stream caps | https://docs.capy.ai/api-reference/streaming | Covered by API-2 and ADR-0016; adopt the reconciliation rules and the periodic re-authorisation (P1) |
| Plain EventSource is unusable because it cannot send an authorisation header; use fetch | https://docs.capy.ai/api-reference/streaming | Note for the web client; cookie auth in the web app avoids it, API keys do not |
| Per-item outcomes (ok, not found, not allowed) for batch operations | https://docs.capy.ai/api-reference/folders/pin-threads | Adopt (P1) for every batch operation in the registry |
| Soft delete with restore for automations; manual trigger ignores enabled state | https://docs.capy.ai/api-reference/automations/restore-automation | Covered by AUT-4 |

### 4.2 Resources and operations

| Capy resource | What it exposes | Page | Gremlet equivalent and gap |
| - | - | - | - |
| Conversations (threads) | create with first message and request id, list, get, rename, regenerate title, archive, unarchive, join, leave, subscribe, take over, mark read or unread, attach or detach a project | https://docs.capy.ai/api-reference/threads/create-thread and its siblings | Issues and runs. Gaps: read markers, subscribe, regenerate title, and "create with first message and a chosen team" as one operation (ISS-10) |
| Messages | list with entry kinds, send with delivery mode, file ids, model override, client key and edit-of, interrupt, cancel queued, send queued now, list versions | https://docs.capy.ai/api-reference/messages/send-message | Comments and run control. Gaps: delivery mode on send (RUN-5), receipts, cancel and send-now, version list |
| Streams | thread and subagent streams with status, run, turn, assistant fragment, tool call, transcript frames | https://docs.capy.ai/api-reference/streams/stream-thread | API-2; add a "until the run settles" mode |
| Subagents | read-only tree, depth-first, with dotted paths, status and subtree usage; per-subagent transcript | https://docs.capy.ai/api-reference/subagents/list-subagents | Session view (RUN-10). Read-only is the right default: redirect by messaging the lead |
| Leads (Captains) | create, list, get, crew list, add or remove crew, digest read | https://docs.capy.ai/api-reference/captains/create-captain | Teams. Gap: a read operation for the team digest and team memory index (TEAM-12) |
| Folders and pins | list folders, file and unfile conversations, pin and unpin per member, batch outcomes; the API cannot create folders | https://docs.capy.ai/api-reference/folders/pin-threads | Missing; see proposal 13 |
| Projects | list, get, shared environment variables (names only, upsert up to 500, delete up to 500) | https://docs.capy.ai/api-reference/projects/list-projects | Add project environment-variable operations that never return values (SEC-1) |
| Files and attachments | declare uploads (250 MB each) and get upload targets; list attachments; short-lived download links | https://docs.capy.ai/api-reference/files/upload-files | Self-hosted: upload to the platform or to object storage (ADR-0025); keep short-lived download links |
| Models | models available to the key, billing route, reasoning modes, default | https://docs.capy.ai/api-reference/models/list-models | Operation to list harness, model and effort choices the member's accounts allow (AGT-6) |
| Users | list active organisation members | https://docs.capy.ai/api-reference/users/list-organization-users | Needed for assignee and mention pickers |
| Issues | create, list with a large filter set (state, priority, assignee, creator, subscribed, mentioned, labels with any, all or none, parent, due buckets), get and patch by code, comments with one level of replies, timeline of changes, relations (blocks, blocked by, related), links to PRs and conversations, file download | https://docs.capy.ai/api-reference/issues/create-issue and siblings | ISS-1 to ISS-3. Gaps: a timeline operation, one-level reply threading, the filter vocabulary (including "mentioned" and "subscribed", which feed the inbox) |
| Issue states, labels, prefix | CRUD for org workflow states (open or closed type, icon, order, default, delete with move-to), labels with colours, issue prefix | https://docs.capy.ai/api-reference/issues/list-issue-states | ISS-8 (workflows configurable per team, P1). Capy's are organisation-wide; Gremlet's per-team workflows need the open-or-closed type on each state so cross-team views still work |
| Automations | create, list, get, patch, enable, disable, delete, restore, trigger, runs list, cancel a queued run, rotate webhook, list, flush and cancel batches | https://docs.capy.ai/api-reference/automations/create-automation | AUT-1 to AUT-5; add runs list and cancel-queued |
| Reviews | start a round keyed to PR head and base, get a round, list rounds for a PR, update finding statuses (up to 100), review settings per repository, review rules, review filters, ignore paths, billing transfer | https://docs.capy.ai/api-reference/reviews/create-review and siblings | GIT-6 (P2). Billing transfer is not applicable |
| Usage | totals by member and model for a window, time series by hour or day grouped by user, conversation or item, balance | https://docs.capy.ai/api-reference/usage/get-usage-report | AGT-9, GOV-8. Add series with group-by; keep tokens and run time as the primary unit, money as optional |

### 4.3 What the agent itself can do (toolset)

The API pages describe the external interface only (the API docs say nothing about agent-side tools). The guide pages describe what agents do inside a conversation; the toolset side of the comparison therefore rests on those pages.

| Agent ability described in the guides | Page | Gremlet toolset (AGT-5, MCP-1, memory tools) | Gap |
| - | - | - | - |
| Set a timer (up to 7 days), wait on a background command (up to 30 minutes by default, 6 hours at most), watch an event up to 30 days | https://docs.capy.ai/async-work, https://docs.capy.ai/machines | "waits and timers" (AGT-5), RUN-9 | Cap values and a list-and-cancel-my-watches tool are not specified |
| Create, edit and start subagents with explicit placement; read their final summaries | https://docs.capy.ai/subagents | Not needed: the roster is configured and the harness calls subagents | none |
| Read another conversation (status, history, PRs, subagents, search, export to a file) without waking it | https://docs.capy.ai/async-work | Issue tools | Add a read-only "read issue session" tool (visibility respected) |
| Message another conversation (arrives as a steer; reply wakes the sender) | https://docs.capy.ai/async-work | Comments and mentions | covered |
| Ask the person for environment variables, tool-server approval, desktop help | https://docs.capy.ai/threads | Asks, approvals, secret requests (AGT-5, ISS-9) | Add "terminal step" and "raise budget" kinds explicitly |
| Draft, edit and set up the project environment; read and replace the setup but never see variable values | https://docs.capy.ai/environment | Management tools (MCP-1) | Add a setup operation (read, replace, test build) once WRK-13 exists |
| Open a PR, watch its checks, answer reviews, archive on request | https://docs.capy.ai/pull-requests, https://docs.capy.ai/threads | Git tools and triggers (GIT-2, GIT-3) | covered |
| Publish a port as a titled preview, list exposed apps | https://docs.capy.ai/machines | WRK-16 | covered |
| Create automations by asking | https://docs.capy.ai/automations | Routines in the toolset (MCP-1) | covered |
| Choose model per subagent; list models | https://docs.capy.ai/models-and-pricing | AGT-6 | covered |

## 5. UX pattern catalogue

(Also published separately for the design thread as the drive file handoffs/GREM-11/capy-ux-patterns.md. Headings here are one level deeper.)

### 1. Messaging a running agent

#### 1.1 Steer, interrupt, queue from one composer
- **Sees and does.** One message box. While the agent is mid-run, plain send steers (the message is read at the agent's next step, nothing is cancelled). A modified send interrupts (stops the current generation, the message becomes the next input). A third key queues the message until the current work ends. At rest all three behave the same. A separate Stop control halts the agent without sending text. Page: `threads`, `async-work`.
- **Pending messages.** Steered and queued messages sit above the box as chips with send now, discard, and pull back into the editor. Page: `threads`. The API gives the same thing: a queued message returns a receipt that can be cancelled or promoted ("send now"), and either call can answer "too late" if the agent already consumed it. Page: `api-reference/messages/cancel-queued-message`, `.../send-queued-message-now`.
- **Why it works.** The common case (a correction) is one key; the destructive one (interrupt loses in-flight reasoning) needs a deliberate chord; the docs state that guidance next to the keys. Pending state is visible and reversible.
- **Gremlet.** RUN-5 already names steer, interrupt, queue. Put the three actions on the issue composer and the team chat (same conversation, TEAM-14/16), with a pending-message strip showing "will arrive at next step" or "after this run". Give the "file as a new issue in the team's queue" option (TEAM-16) as a fourth, visibly different action. Show the delivery mode as a label on the sent message afterwards. Handle "too late" explicitly.

#### 1.2 Edit a sent message
- **Sees and does.** Editing an earlier message makes the agent continue from the edit; the original stays reachable through a version switcher. The workspace is not rewound, and the agent is told so. Pages: `threads`, `faq`, `api-reference/messages/list-message-versions`.
- **Gremlet.** Optional. The honest note ("files on the worker were not rewound") is the part worth copying. P2.

#### 1.3 Dictation and attachments
- **Sees and does.** A microphone button transcribes at the cursor; the person accepts or discards; undo removes the whole dictation. Attachments are delivered onto the agent's machine. Page: `threads`.
- **Gremlet.** MOB-2 already lists voice dictation and attachments; the detail to adopt is that attachments are materialised on the worker in the issue's workspace and the agent is told the path.

#### 1.4 Directives inside a message
- **Sees and does.** Short key=value and bang flags in a message (model, effort, queue versus steer, where to run) are parsed and stripped before the agent sees them; ambiguous values prompt instead of guessing; conflicting flags are rejected. Page: `integrations/slack` (chat-specific syntax, but the behaviour is generic).
- **Gremlet.** Composer chips and a slash menu for the same options on an issue comment (team, model, effort, steer/queue). Never guess on ambiguity.

### 2. Status vocabulary and "waiting on you"

#### 2.1 Derived status plus an orthogonal attention flag
- **Sees and does.** Status is never set by hand: working, waiting (turn ended expecting an event: CI, timer, subagent, long command), failed (last turn errored; clears at the next turn), idle (shows time since last activity). "Needs you" is a separate flag: the agent or a teammate needs an answer, a decision, variables, a tool-server approval, a hand on the desktop, or credits. A thing can be waiting on CI and need you at once. Replying or completing the request clears it. Pages: `threads`, `troubleshooting`; the API collapses status into one field with the same words plus archived: `api-reference/overview`, `api-reference/migration`.
- **Why it works.** Two independent dimensions answer two different questions: "is anything happening?" and "does anything need me?". Collapsing earlier multi-field status into one made polling trivial (API migration page).
- **Gremlet.** ISS-8 lists "needs you" as an issue status. Consider keeping it a status for issues (one row, one state) but also exposing it as a flag on teams and runs, because a team can be waiting on CI while an unrelated ask is open. Run outcomes (RUN-8) map to working/waiting/failed/idle. Derive, never hand-set.

#### 2.2 The waiting line
- **Sees and does.** When a turn ends waiting, the last line names the exact event with links (the PR, the subagent, the timer). An activity bar lists every active watch (timer, background command, PR) each with "stop watching". If the event already happened, the person can tell the agent. Page: `async-work`.
- **Gremlet.** On the issue and team page: "Waiting on: CI for PR #12, timer 14:30, issue GREM-7" with a cancel per item. Fits RUN-9.

#### 2.3 Sidebar and inbox row anatomy
- **Sees and does.** Unread is a bold title; unread mentions are a badge; the right edge shows a status icon or time since activity; an idle row's second line shows PR state (checks, failing, ready). Page: `threads`.
- **Gremlet.** Inbox (NTF-1) and issue list rows use the same four signals: unread, mention count, state icon or idle age, and a deliverable line (PR failing/ready).

### 3. Asks, approvals and structured questions

- **What the docs show.** The needs-you screenshot is a desktop request with Open desktop and Done controls (`threads`). The thread object in the API carries a pending ask (structure lives in schema pages; the guide pages do not describe its fields) (`api-reference/threads/get-thread`). A tool-server connection request is a review-and-add card whose secrets are typed in a form, never in chat (`integrations/mcp`). A model run-out raises a stop card with "wait" or "use" that only the owner can answer (`models-and-pricing`). The tracker integration renders a clarifying question as a selection prompt (`integrations/linear`). Docs silent: a single generic catalogue of ask kinds.
- **Pattern.** Every ask is a card inside the conversation with: what is needed, the consequence of each choice, one-tap actions, and an owner who may answer. Answering clears the flag and wakes the agent.
- **Confirm-the-consequence variant.** The API can refuse an action that would change who can see something and demand an explicit confirm flag on the retry (`api-reference/captains/add-captain-crew`). Use for any approval whose side effect is not obvious.
- **Gremlet.** ISS-9 and GOV-3 cover multiple choice, approval, secret and manual step. Specify one card component with kinds: choice, approval (with "approve once" and "save as rule", GOV-4), secret, terminal step, browser step, "raise budget". Show who may answer (the responsible member, D29) and disable the card for others with the reason.

### 4. Requests for secrets, a terminal, or a desktop step

- **Secrets.** Values are set only in the app, never through a tool; the agent sees names and set/unset. Three scopes: shared (any project member, lowest priority), personal (yours, beats shared), thread (set from the composer, highest priority, write-only, applied to running machines at once). The list shows names; an eye icon reveals one value to an authorised member. The docs are candid that printed values are not masked and end up in the transcript, and advise scoped, revocable credentials. A shared thread lets whoever drives it read your personal values. Page: `secrets`, `admin/security`.
- **Mid-run request.** The agent asks for a variable; the person provides it through a form and it lands on the running machine. Pages: `secrets`, `threads`.
- **Terminal and desktop.** A shell on the agent's machine opens from a plus menu and wakes the machine if asleep (`threads`, `machines`). A desktop view is streamed into a tab (`machines`). A person-assisted desktop step appears as a needs-you card with Open desktop and Done (`threads`). Docs silent on a generic "please run this command" card for a terminal; the Gremlet-side equivalent is ours to design.
- **Gremlet.** SEC-1 covers scopes (org, project, member, issue). Add the three-level precedence and the plain "printed values are not masked" notice. The terminal request card opens a restricted terminal on the worker (D36 for sign-in, WRK-17 later) with a Done button; it must say which worker, which workspace, and which member's identity the terminal acts as. A desktop step maps to WRK-15 (P2).

### 5. Live views of a machine

- **Sees and does.** Tabs for shell, desktop, in-app browser, files, diffs, services, previews, each opened from one plus menu. Services show status dots (up and listening, running, done, not ready). A published port becomes a titled link under "Exposed apps"; the docs warn the URL works like a password while the machine is awake and that visiting it extends the awake period (`machines`, `environment`). A phone or non-shell machine appears as a screen-only tab with direct manipulation, a toolbar, and a strip of screenshots the agent took; the agent keeps working while the person drives unless told to wait (`cloud-phones`).
- **Why it works.** One place to look at the machine, with the same tab chrome for every kind of view; the agent's own screenshots give a history without recording video.
- **Gremlet.** RUN-12 (run panel: diff, processes, previews, terminal, usage). Use a tab per view with service dots. Prefer authenticated previews through the platform proxy (WRK-16) over an unauthenticated URL. A "who is driving" indicator and a "pause the agent" button when a person takes the mouse. Browser live view is NCW-7.

### 6. Pull requests and review findings

- **PR page and link to the work.** Each PR has its own page found by URL, owner/repo#number, branch or title; it has a Chat button that opens the conversation that owns it. The owner is whoever last pushed; PRs opened by a person are unowned until the agent pushes or is mentioned (`pull-requests`).
- **Merge menu.** One menu: squash, merge commit, rebase, update branch, auto-merge. When blocked it says why. Force-merge uses the person's own bypass rights, and every action is posted as the connected account (`pull-requests`).
- **Live status card.** One card per PR, updated in place; only terminal events (merge, close) produce a message (`integrations/slack`). Preview deployments fold into one button with a ranked choice of link and state (`integrations/vercel`).
- **Per-event wake policy.** For human feedback, CI results, conflicts, and each review bot: React, Keep as context, or Ignore; org default overridden per user (`async-work`, `pull-requests`). A failing check wakes at once, passes are batched; a merge or conflict wakes only if a person wrote in the last 3 days (`pull-requests`).
- **Review findings.** Each finding has a scenario, category (bug, risk, maintainability, refactor), severity (high, medium, low), confidence (confirmed, investigate), file and line. Non-defect notes are separate. Triage states open, resolved, irrelevant; the owning conversation triages automatically and fixes high-severity items before reporting ready; a person can override. Re-reviews carry open findings forward and never re-raise irrelevant ones. Policy per repository: off, once, every push. A posting threshold (default medium) controls what appears on the host (`review`).
- **Gremlet.** GIT-3 to GIT-6 cover this. For the UI: a PR chip on the issue (checks, review state, mergeability), the merge control showing blocked reasons, a findings list on the issue with the same two axes (severity, confidence) and three triage states, and the three-mode wake policy per event type per team (extends RUN-2). Findings are filed as issue comments the team acts on (RUN-13).

### 7. Organising work: folders, tags, pins, search

- **Sees and does.** Pinned items (private) and folders (private or shared, flat, an item can be in several) at the top of the sidebar; organisation-wide coloured tags, at most 20 per item; grouping by project; saved filter views; bulk actions with shift-range select and an undo toast; automation-created and archived items hidden by default; unread and mention badges; keyboard jumps to the first nine items. A command palette searches titles, codes, messages (not tool output), PRs, automations and settings; a Tab key turns the typed text into a new item. Item codes are a project prefix plus a number and open even when archived. Long conversations get tick marks in the margin, one per human message, with hover preview and click to jump. Page: `threads`, `projects`; board operations in `api-reference/folders/*`.
- **Gremlet.** ISS-2 (views, saved views), ISS-12 (search). Adopt: issue keys with an editable prefix (the issue state, label and prefix APIs show this is table stakes), pins and folders for issues and teams, saved views, bulk actions with undo, palette with "create issue from this text" (ISS-10), margin ticks on long sessions (RUN-14).
- **Archive as dormant.** Archive means done: keeps organisation, leaves PRs open, later events are stored as context but do not start work, and a person's message revives it (`threads`, `async-work`). Gremlet maps this to closing an issue.

### 8. Device pairing and moving work between machines

- **Pairing.** The headless CLI prints a link, a QR code and a short code. The approval page shows the hostname and system, asks which organisation and what to call the device, and requires ticking that this is the machine being set up right now; the terminal confirms back. The docs warn never to approve a code someone else sent you. Then `status`, `doctor`, `verify` for self-diagnosis; revoke from device settings forces a re-pair (`dock`).
- **Machine and checkout picker.** When starting work, pick where it runs and which checkout: a new worktree from the latest remote base (default), an existing worktree, or the current checkout. "Scan a folder" links local clones by matching their remotes (`desktop`).
- **Per-device settings.** Keep awake while agents run, who may run work on it (personal or shared), whether the app stays online when the window closes, offline behaviour (work waits up to 24 hours, then resumes on reconnect) (`desktop`, `admin/security`).
- **Moving work.** A chip shows where the conversation runs and offers other destinations. A move ends the current turn and the agent resumes with a note of what moved. It carries commits (including unpushed), staged, unstaged and untracked files and non-repository workspace files; it leaves gitignored files, large untracked files, files outside the workspace and running processes. It is refused mid-merge or rebase, or when other work shares the source machine; refusals name the cause and offer the fix such as linking a folder (`desktop`).
- **Access prompts.** Work started from elsewhere on someone's personal computer asks its owner first; "always allow" is available (`admin/security`, `async-work`).
- **Gremlet.** WRK-3, WRK-12, WRK-20 already cover pairing and migration. Adopt the pairing page's anti-phishing details, the "what travels and what does not" statement in the move dialog, refusal-with-fix, doctor in the CLI, and the checkout picker defaulting to a fresh worktree. Move needs the sign-in check of D30 as one more named refusal.

### 9. Environment and setup

- **Sees and does.** Per project: size, an initialize script (once), a refresh script (after each checkout), startup entries (long-running processes with a port), named commands (launched by click or by the agent by name, each in a titled terminal whose logs anyone can open), and snapshots. The agent sees names only, plus one note after boot saying what came up. A failed setup does not stop the machine: it boots with a warning naming the repo and phase, and the agent can try to repair it. Setup can live in the repository as a file; then the app shows it read-only, the agent tool refuses to edit it and points to the file, and a test build from a branch never activates. Version history with rollback applies either way. A built-in setup skill tests commands before saving. Page: `environment`, `machines`.
- **Gremlet.** WRK-13. Adopt degraded-not-dead, the post-boot note, repository-owned config with a read-only UI, test build without activation, and "ask the team to set up this project" as a skill. Snapshots map to a per-worker cache and are P1.

### 10. Drive, instructions, skills

- **Drive.** Files outside git at organisation, project, personal and per-lead scope, saved automatically; a browser with upload, edit, delete, and a history tab that shows each version's author and a restore that creates a new version; a clear "drive is full" card in the conversation and on the page (`drive`).
- **Instruction layering.** A root instruction file at organisation or personal scope in the drive, the repository's root file, nested files loaded lazily the first time work touches that subtree, and glob-scoped rules with frontmatter. A shared context budget with a visible truncation marker. A placement guide (narrowest scope; no essays; no per-file trivia) (`instructions`).
- **Skills.** A folder with a described entry file; only name and description are visible until loaded; description should open with when to use it. Typing a trigger character in the composer lists skills with their source; precedence is repository over drive over built-in over plugin (`skills`).
- **Gremlet.** Rules (D44) already generalise this. Take the UI details: a context-budget meter on the effective-context view (CTX-16), a visible truncation marker, a composer picker with source badges and precedence, drive version history with authoring run and restore, and the "full" card.

### 11. Automations (routines)

- **Sees and does.** A stored prompt with up to 20 triggers (schedule, webhook, repository events, manual); cron with timezone and defined daylight-saving behaviour; missed runs coalesce into one; an optional plain-language "run only when" gate judged by a cheap model per event; pinned model; each firing either a new conversation or a standing one; an explicit run-as identity (a service identity is recommended) whose eligibility is rechecked every run, and an automation whose human run-as leaves is disabled with a reason; an optional per-day cap that records skipped runs visibly; the webhook URL is the credential, shown once, rotatable, deduplicated by an idempotency header, and its body is delivered as untrusted data (`automations`).
- **Gremlet.** AUT-1 to AUT-5. Adopt the run-as recheck and disable-with-reason, the visible "skipped" run, the run-when gate, and show-once webhook URLs.

### 12. Notifications

- **What the docs say.** A settings page controls sounds, system alerts, and device and push alerts for "finished" and "needs you"; requests and failures are separate toggles; a phone browser can follow and reply and, on iPhone, gets push after adding to the home screen (`threads`, `desktop`, `faq`). Docs silent on a per-event matrix.
- **Gremlet.** NTF-2 matrix: event type by channel. Principle 3 of the PRD (every notification names exactly what the person must do) is stronger than anything the docs state; keep it.

### 13. Settings, admin and trust

- **Layering.** Organisation tab and personal tab for the same setting, personal overriding the default (`async-work`, `threads`). A settings search box (`threads`).
- **Connection health vocabulary.** Connected, needs connection, needs reconnect, missing permissions, registration refused, unavailable, not checked, disabled; each with one fix and a Test button that shows which step failed (`integrations/mcp`). Each state of an optional integration maps to a button (retry, contact support) (`cloud-phones`).
- **Update needs you.** An update that adds a server, key or wider scope pauses until a person reviews it; one-click rollback; "enabled" differs from "remove" (`integrations/plugins`).
- **Setup wizards with live verification.** Numbered steps with copyable pre-filled commands, a Verify button that reports what it actually proved (for example "signing works" versus "the service accepts it"), and blast-radius warnings when a shared trust object is about to be overwritten (`cloud-credentials/*`).
- **Lock-out guard.** A setting that can lock people out (require single sign-on) stays disabled until a test sign-in has succeeded after the last change, the domain is verified, and the connection is active (`admin/single-sign-on`).
- **Visibility.** Items are shared by default and private on request; admins see metadata only for private items; folders grant no access (`admin/security`).
- **Honest tables.** Permissions with a reason for each (including ones granted but unused) and plain statements on what is not masked or not stored (`admin/security`, `secrets`).
- **Gremlet.** Apply the health vocabulary to workers, harness accounts, MCP connections and git connections; use the lock-out guard for the future SSO and "forbid third-party subscription logins" switches (GOV-11); publish a permissions-and-data page.

### 14. Mobile

- **What the docs say.** No native app; the web app works in a phone browser and installs to the home screen for push. Start, follow and reply to work on a paired computer from the phone. Message-margin ticks are hidden on phones. The phone tab for device views is the same tab as on desktop (`faq`, `desktop`, `threads`, `cloud-phones`). Docs silent on mobile-specific layouts.
- **Gremlet.** WEB-4 and MOB-1 to MOB-6 already go further. Keep the same tab and card components; put "needs you" first in the mobile inbox with inline approve/answer.

### 15. Other patterns worth taking

- **Digest.** The lead rewrites one document on every state change: needs you, new, in progress. It is pasted into the chat when something needs the person, and replying acts on it; a question about one crew thread is answered in that thread (`captains`). Gremlet: TEAM-12 digest, plus an org-level "what needs you" digest; the inbox is the structured version.
- **Draft then start.** A lead lays out child tasks as inert drafts, refines them, then starts them in dependency order, choosing per child between a shared tree (read-only work) and a fresh checkout (writers); the start result echoes placement and machine id (`subagents`). Gremlet: the lead's sub-issues as drafts, with a worker/workspace choice echoed on each.
- **Side conversation and fork.** A side chat is a quick question with full context, same machine, no report-back; a fork is a copy on a fresh machine (`async-work`). Gremlet: "ask about this issue" without disturbing the run; fork an issue into a new one with a summary.
- **Cross-reference without waking.** Mentioning another conversation lets an agent read it without waking it; messaging is an explicit act and arrives as a steer (`async-work`). Gremlet: issue links give read access; a comment is the message.
- **Fail-closed routing.** Unroutable inbound work shows a persistent error linking to the fix; the system never guesses a project (`integrations/linear`). Gremlet: an "unrouted" state for webhook- or routine-created issues.
- **Run-out card.** When a connection hits its limit the work moves to the next connection with a note and returns when healthy; or it stops with a card offering wait or use, answerable only by the owner (`models-and-pricing`). Gremlet: AGT-10 as a card with the same two choices.
- **Symptom-to-fix troubleshooting.** Every error state links to an anchor; every issue and run has a copyable code to quote (`troubleshooting`, `support`).
- **Stop versus archive versus mute.** Stop interrupts the run only; archive ignores later events until reopened; mute ignores plain replies but accepts direct mentions; an aside excludes a message from the agent's context (`integrations/slack`, `integrations/linear`). Gremlet: four comment-level controls on an issue.

## 6. Proposed PRD changes

At most 25, ranked by value. Each names the requirement it adds or changes, a proposed priority, and what it costs in scope. They are proposals for the owner; nothing has been edited.

| # | Proposal | Requirement and change | Priority | Cost in scope |
| - | - | - | - | - |
| 1 | Ask and attention model | Change ISS-8 and RUN-8; add ASK-1 to ASK-4: "needs you" is a flag on issues, runs and teams as well as an issue status; one ask card component with fixed kinds (choice, approval with approve-once and save-as-rule, secret, terminal step, browser step, raise budget, limit run-out); each card names who may answer and what each choice does; answering clears the flag and triggers a run. | P0 | Small: one component and one enum; the spec removes five separate designs for the same idea (https://docs.capy.ai/threads, https://docs.capy.ai/models-and-pricing, https://docs.capy.ai/integrations/mcp). |
| 2 | Delivery receipts and a pending-message strip | Extend RUN-5 and TEAM-16: every steer, interrupt and queued message returns a receipt; a strip above the composer lists undelivered messages with send now, cancel and edit; the outcome "too late" is defined. Keep queue itself P1, but pull the strip and receipts for steer and interrupt into P0. | P0 (steer, interrupt), P1 (queue) | Small to medium: a receipt id per message and two API operations (https://docs.capy.ai/api-reference/messages/cancel-queued-message). |
| 3 | Per-event wake policy | Add to RUN-2: for each event type (person feedback, CI result, conflict, each review bot) a team or organisation setting React, Keep as context, or Ignore, with a personal override; failing CI wakes at once and passes are batched; merge and conflict events wake only when a person wrote within a configurable window (default 3 days); closed issues never wake. | P1 | Small: a settings table and three checks in the trigger dispatcher (https://docs.capy.ai/async-work, https://docs.capy.ai/pull-requests). |
| 4 | Service identities and API conventions | API-3: service users with role, project allowlist and a token or run-time cap; keys are minted only in the app and resolve their principal on every request. AUT-1: run-as is rechecked at every firing and a departing person disables the routine with a stated reason. API-4 and API-5: request ids on creates, a client key on comment send, per-item outcomes for batches, and the existing not-found rule for foreign organisations extended to resources a member may not see. | P0 (client key on comments), P1 (service users, run-as recheck, request ids) | Medium: mostly specification; a retry-safe comment send is hard to add after clients ship (https://docs.capy.ai/api-reference/authentication, https://docs.capy.ai/automations). |
| 5 | Setup that degrades instead of failing, and can live in the repository | WRK-13: a failed setup still starts the workspace with a warning naming repository and phase and lets the team repair it; the agent gets a note after boot on which startup entries are up; setup can be a file in the repository (the UI shows it read-only, the agent tool refuses and points to the file, a branch test build never activates), with versions and rollback either way. | P1 | Medium: aligns with CTX-10's rules-in-repository model (https://docs.capy.ai/environment). |
| 6 | Pairing and move details that protect people | WRK-3: the approval page shows hostname and system, asks for the worker name, requires an explicit "I am setting this up now" tick, and the terminal confirms back; the CLI warns not to approve codes someone else sent. WRK-12: the move dialog states what travels (commits including unpushed, staged, unstaged and untracked files, workspace files) and what does not (ignored files, large untracked files, files outside the workspace, running processes) and refuses with a named cause and a fix (mid-merge, other work on the source, unlinked folder, missing sign-in on the target, D30). | P0 | Small: text and refusal cases in features that are P0 already (https://docs.capy.ai/dock, https://docs.capy.ai/desktop). |
| 7 | Human-readable issue keys | ISS-1: every issue has a key made of a project prefix and a number (prefix editable, 1 to 8 letters, key still opens after archive), used in the CLI, comments, branch names and commit messages. | P0 | Small: the schema already stores the prefix and counter (architecture 8, organization table); the PRD only has to say it (https://docs.capy.ai/api-reference/issues/get-issue-prefix). |
| 8 | Server-side read state and subscriptions | NTF-1: per-member read markers on issues and mention counts, mark read and unread, and follow an issue without owning it; the inbox is driven by them so every client agrees (CLI-1). | P0 (read markers), P1 (subscribe) | Small to medium: one table and two operations (https://docs.capy.ai/api-reference/threads/mark-thread-read). |
| 9 | Limit run-out card and note | AGT-10 UI: when a limit hits, the team switches to the next account by the member's rules and posts a note on the issue, returns when the first is healthy, or stops with a card (wait or use the API key) that only the responsible member can answer; the picker and usage show which account paid for each run. | P0 (card, note), P1 (picker badges) | Small: presentation of an existing requirement (https://docs.capy.ai/models-and-pricing). |
| 10 | Connection health vocabulary with a Test button | AGT-13, WRK-5, GIT-1: one set of states (connected, needs connection, needs reconnect, missing permissions, unavailable, not checked, disabled) with one fix each and a Test button that shows the failing step, used for harness accounts, MCP connections, git connections and workers; import MCP server config from the three harnesses' own files. | P1 | Medium: a state machine and a check per connection kind (https://docs.capy.ai/integrations/mcp). |
| 11 | Findings data model and triage | GIT-4 and RUN-13: a finding (severity high, medium, low; confidence confirmed, investigate; file and line; scenario) and triage (open, resolved, irrelevant) as first-class objects on an issue, filled by a person, a team or later the review agent; later reviews never re-raise irrelevant ones; the owning team triages and fixes high severity before reporting ready. GIT-6 itself stays P2. | P1 | Medium: data model and one list view; makes human review comments actionable (https://docs.capy.ai/review). |
| 12 | Routine hardening | AUT-2 and AUT-3: define daylight-saving and missed-run behaviour; a per-day run cap with a visible skipped run; webhook URL shown once, rotatable, idempotency header, size cap, body delivered as untrusted data; a runs list with failure reasons and cancel for queued runs; an optional plain-language run-when gate (P2). | P1 | Small: spec plus a counter (https://docs.capy.ai/automations). |
| 13 | Palette and organising | CLI-3 and ISS-2: command palette that creates an issue from typed text (ISS-10); pins and shared folders for issues and teams; bulk actions with undo; routine-created issues hidden from the default list. | P0 (create from palette), P1 (rest) | Small to medium: UI work (https://docs.capy.ai/threads). |
| 14 | Context budget and truncation marker | CTX-16: the effective-context view shows a budget meter and marks every truncated rule; a composer picker lists skills with source badges and precedence. | P1 | Small: the compiler already measures size (https://docs.capy.ai/instructions, https://docs.capy.ai/skills). |
| 15 | Drive history and quota card | DRV-1: version history shows the authoring run and restores as a new version; an operator-set quota with a "drive is full" card in the issue and on the page. | P1 | Small to medium (https://docs.capy.ai/drive). |
| 16 | Secrets notice and precedence | SEC-1: precedence issue over member over project over organisation, issue values write-only, a one-value reveal for authorised members; until SEC-2 ships the interface says plainly that printed values are not masked in transcripts and recommends scoped, revocable credentials. | P0 (notice, precedence), P1 (reveal) | Small (https://docs.capy.ai/secrets, https://docs.capy.ai/admin/security). |
| 17 | Worker settings and access approval | WRK-20, DSK-2: per worker keep-awake while agents run, stay online when the window closes, personal versus shared with approve or deny for requests from elsewhere and "always allow", offline wait policy; a folder scan that links local clones by remote; a checkout picker defaulting to a fresh worktree. | P1 | Medium: protects sharing, the riskiest P1 feature (https://docs.capy.ai/desktop, https://docs.capy.ai/admin/security). |
| 18 | Lazy repositories | Project: a repository is primary (cloned on every workspace) or lazy (known by a one-line generated description and cloned on demand); the model lists lazy ones when a task names or needs them. Fits CTX-9's read-code-on-demand teams. | P1 | Medium: description generation and an on-demand clone path (https://docs.capy.ai/projects). |
| 19 | Organisation model policy | GOV-11 neighbours: allow and deny lists of models per organisation, pin a team to one account, and pinned routines that fail visibly when their model is turned off; "no silent fallback" stated in AGT-6. | P1 | Small (https://docs.capy.ai/models-and-pricing). |
| 20 | Comment-level controls on an issue | ISS-3: stop (interrupt the run only, the issue stays open), mute (ignore plain replies but accept direct mentions), aside (a comment excluded from agent context), archive; ephemeral confirmations; closed issues revive on a person's comment. | P1 | Small (https://docs.capy.ai/integrations/slack, https://docs.capy.ai/threads). |
| 21 | Read another issue's session without waking it | MCP-1 and TEAM-5: a read-only toolset operation to read another issue's status, comments and session (visibility respected, size capped), so leads can learn from sibling issues without a message. | P1 | Small (https://docs.capy.ai/async-work). |
| 22 | Side conversation and fork | RUN-5 and ISS-6: ask a question about an issue with full context without steering the run; fork an issue into a new one with a summary and a worker choice. | P2 | Medium (https://docs.capy.ai/async-work). |
| 23 | Message editing with versions | RUN-5: edit a sent message; the team continues from the edit; the original stays as a switchable version; the interface says the workspace was not rewound. | P2 | Medium: transcript branching (https://docs.capy.ai/threads). |
| 24 | Lock-out guard and widening review for settings | GOV-11 and INT-4: settings that can lock people out (require SSO, forbid logins) cannot be enabled until a test succeeded after the last change; a plugin or MCP update that adds a server, key or scope waits for a person and can be rolled back. | P2 | Small once those features exist (https://docs.capy.ai/admin/single-sign-on, https://docs.capy.ai/integrations/plugins). |
| 25 | Per-key scopes and an organisation-level needs-you view | API-3: scopes on keys beyond principal role; TEAM-12 grows an organisation-level digest of what needs people, rendered from the inbox. | P2 | Medium (https://docs.capy.ai/api-reference/authentication, https://docs.capy.ai/captains). |

## 7. Limits of this review

- The 212 schema pages were skipped; field-level facts (the structure of a conversation's pending ask, the seven trigger kinds of an automation, the run-as shape) are not described.
- The docs describe a hosted product. Statements about limits, defaults and timings (for example the 3-day wake window or the 24-hour offline wait) are Capy's, quoted as such, and not recommendations for Gremlet's values.
- Where Capy's pages say nothing (a generic ask catalogue, a terminal request card, mobile layouts, a notification matrix, agent-side tool lists), this review marks the gap and proposes nothing beyond what Gremlet's own requirements already imply.
