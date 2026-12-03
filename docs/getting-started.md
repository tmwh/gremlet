# Your first hour in Gremlet

This guide starts where the [install guide](deploy/install.md) ends: a server that answers, an address people open, and a one-time setup code. It walks the five steps the welcome page checks off for a new instance — a worker, a harness login, a repository, a team, and an issue — and the people, projects and limits around them.

Every step below has a matching acceptance test in the [M1 specification](m1-specification.md) section 4, so a person can follow the same path by hand: US-02 and US-03 for the administrator and the people, US-05 to US-07 for the worker and its logins, US-08 for the project, US-09 to US-11 for staffing and instructions, and US-12 to US-14 for the first run.

## 1. The first administrator and the organization

Open the instance's address. It asks for a setup code, because no administrator exists yet. The code is printed in the server's log at startup and by the installer when it finishes; `docker compose logs server` shows it again on a container install. It is one-time and expires.

One form creates three things: the administrator (email, name, password), the organization (a name, a slug for its address, and the prefix of its issue keys, such as `GRM` for `GRM-42`), and that administrator's membership at the **owner** role. The prefix is what everyone will see on every issue, so choose it once — issues keep the keys they were given even if the key later changes.

From then on the sign-in page is the front door, and the welcome page lists the five steps above until each is done. Only owners and admins set an instance up, so a member who signs in sees the work rather than the checklist.

## 2. The people

Settings → Members holds the roster. Three roles: an **owner** and an **admin** can change the instance's settings, its keys, and other people; a **member** works with issues, teams and projects. An owner can do everything an admin can, and the last owner cannot be removed.

To add someone, make an invitation link: choose the role, add an email if you want the link tied to that address, and copy the link. Gremlet sends nothing — you pass the link on yourself, which is what makes it work on an instance with no mail server. The invitation says which organization and which role it grants, and the role stays on the person after they join and on every later sign-in. Pending links are listed with the roster and can be revoked before they are used.

Two kinds of credential come later and are worth knowing now. A member's password and sessions live under Settings → Security, where an owner or admin can also cut every credential of a member who loses a laptop. Personal access tokens under Settings → Tokens are for scripts and CI: they carry scopes, can be revoked individually, and should be used from a file rather than a command line (see the [CLI guide](cli.md)).

The inbox in the sidebar is where a person hears from teams: a question, a request for approval, a run that needs a decision, and a mention all land there, and notification rules under Settings → Notifications decide what also reaches a phone.

## 3. A project and its repository

A project is the container for teams, issues and repositories. Projects → Add a project asks for three steps:

1. **The project.** A name and the prefix of its issue keys. A repository is optional here and can be attached later.
2. **Who works on it.** One team, made from a template or by hand, or nobody yet and a hire later. Most people start with a template: the built-in ones describe a lead and the specialists it may delegate to.
3. **What the teams use.** The workspace policy and the default worker pool, if you want the project's work to land on particular machines.

A public project is visible to the whole organization; a private one only to the people and teams given access to it, through the project's **Who has access** panel, where an owner or admin picks a person or a team and presses Give access. Owners and admins see every private project and team.

A GitHub repository is attached by its URL and default branch, once the instance has a GitHub App (Settings → GitHub, described at the end of the [install guide](deploy/install.md#6-connect-github-optional)). Teams then clone and push through the App's installation, and pull requests they open are attributed to the installation rather than to a person.

A project also names an **intake team** and rules that route work into it, so an issue created without an assignee lands somewhere sensible. Readers of a large repository are served by the workspace policy: a blobless or sparse fetch, one copy per worker, and read-only copies for teams that must not write.

## 4. A worker and its harness logins

Gremlet runs nothing itself. A worker is a machine that holds the checkouts and runs the agent CLIs, and it connects out to the platform, so it needs no inbound port.

**Pair it.** On the machine that should run work, install the CLI (install guide, step 4) and run `gremlet worker pair`, or open the desktop app on a Mac and press "This computer". The command prints a code; confirm it in Workers → Pair. The worker's key is bound to that instance: if the file is edited to point elsewhere, `gremlet worker run` refuses to start, and moving the instance to a new address means pairing every worker again.

**Sign a harness in.** A worker reports the agent CLIs it can run. Open the worker's page in Workers and sign in to Claude Code, Codex CLI or oh-my-pi there. The sign-in happens on the worker, in a terminal the web app shows, and the CLI's own login runs as the worker's user: Gremlet never sees or stores the subscription token. oh-my-pi's subscription logins ask you to read a notice that names the risk per provider before it can be used, and records that acknowledgement.

**Choose the harness itself.** A team runs one harness, and the three Gremlet drives differ in what they can offer a run — subagent events, subagent tools, the compaction threshold, the instruction files they read natively. [Harnesses](harnesses.md) has that comparison and the rest of the login path.

**Choose the login.** A worker may hold more than one login for a harness. "Use this login" picks the one Gremlet uses, and the choice can be changed at any time; a run waiting on a subscription limit is not moved to another login of the same provider.

**The organization's keys.** Settings → API keys holds one key per harness and provider for the whole organization, which is the fallback when a worker has no login or when you want unattended runs to bill to an API key rather than a subscription. Keys are encrypted under the master key, are never shown again after they are saved, and only owners and admins can change them. A team's next run uses the login on the worker it lands on, or the organization's key for that harness and provider; Workers → a worker → a team shows exactly which credential a given team would use.

**Containers or the host.** A personal worker runs attempts in directories on the machine. A shared worker must run every attempt in a container, so one team's work cannot read another's: `gremlet worker run --runtime container` with the workspace image, CPU, memory and process limits set per run. `gremlet worker checkout add <path>` lets a worker use an existing checkout without Gremlet ever resetting, cleaning or stashing over your uncommitted work, and `gremlet worker doctor` reports what the machine is missing.

## 5. Models

Gremlet does not have a model of its own: a team asks a harness for a model, and the harness and the credential decide what is available. Two things keep that predictable.

Every agent of a team — the lead and every subagent — has its own model and effort setting, editable on the team's roster. The catalogue behind that field reports how a given model is written for the harness, which of the providers the organization's key can serve, and what the model costs, so choosing a name is a choice between runtimes rather than a guess.

The price table on the Usage page turns token counts into money. Add a price for the models your teams use if the built-in table does not know one, because cost budgets and the usage summary are only as good as those prices. Usage itself is summed per organization, project, team and model, and the budgets in the next section can stop work before it costs more than you want.

## 6. Teams

A team is a lead and the subagents it may delegate to, with one harness, one repository access setting, and instructions. Two ways to make one: instantiate a template, or set it up by hand.

**From a template.** Settings → Team templates lists the organization's templates and the built-in ones. Before instantiating, Gremlet shows a preview of every team the template's tree would create, so a template that hires two sub-teams does not surprise you. Instantiation creates the whole subtree in the project you choose, and a template saved from a team you like keeps the tree under it.

**By hand.** A project's page adds a single team with its lead; the roster then takes subagents, each with a name, role, instructions, model, effort, tools and repository access.

**Hiring on demand.** A managing team's template lists the child teams it may hire. A hiring policy sets the limits — how many, how deep, which models, how much budget may be carved — and a hire request arrives as a preview a person approves or refuses. A team hired this way can be dismissed, which archives it and everything under it, or kept, which makes it part of the standing org chart; nothing is deleted, so its history stays readable.

**Instructions.** Rules say how work is done, addressed to a person, a team, a project or everyone; an organization sets its own under Settings → Rules, and a team keeps the ones it owns on its page. All of it is compiled per run into what each agent is told. The team's **Context views** show what every agent of the roster would be told and why — which rule contributed each part, what the harness loads itself and what Gremlet delivers, and where a narrower rule replaced a broader one — which is the fastest way to find out why an agent does not know something. Team memory entries, edited on the same page, hold what a team has learned that should survive its runs: the lead reads their index and opens the ones it needs.

**Who works for whom.** Any team can be moved under another team or a member, in any project, and its subtree moves with it. The org chart shows the tree, and a managing team's line shows the capacity it may still fill.

## 7. The first issue and its run

Create an issue in a project, or press New issue anywhere. It gets a key from the project's prefix. Give it a title, a description, and an assignee: exactly one team, or one member. Assigning an issue to a team is what starts work — the next time that team's worker is free, the team's lead starts a run for it.

A run is one session of one team on one issue. Its page shows what it is doing, and the transcript keeps every event in order across runs and agents: what each agent was told, what it said, which tools it called, and what came back. A run can be steered while it works. A comment the team should act on immediately is delivered as **steer**, which joins the running turn; **interrupt** stops the current turn and delivers the message instead; **queue** waits until the end of the run; and the default, **trigger**, wakes the team when it is idle and is read at its next run otherwise.

The whole of it is in [rules, context and team memory](context.md) and [deliverables and their reviews](deliverables.md).

A team that needs something from a person asks for it: a question with answers, an approval of one exact call with its arguments, a secret, or a step only a person can do such as signing in to something. These land in the inbox and on the issue, and a run waits until they are answered or the wait is cancelled. Settings → Approvals decides which calls need a person at all, per organization, project or team.

Work can be stopped and resumed without losing anything. Stopping a run cancels it and holds its issue; an issue, a team, a project or the whole organization can also be paused, which starts no runs inside it until the pause is released, and the workspace's resume control releases the pauses a person placed. Ending a run without its worker is also possible: the attempt is marked lost, its lease is fenced so the old worker cannot report over the next attempt, and the issue starts fresh. Three things stop work on their own — a used-up budget, a subscription limit on a worker's login, and the no-progress guard — and each says so in the inbox rather than leaving a team silently idle.

## 8. Where the limits are

Nothing in Gremlet is unbounded, and every bound is visible before it is reached: budgets on tokens, run seconds, runs or cost per organization, project, team or issue; run guards that cap a run, back it off after failures, and hold an issue whose team stops making progress; subscription-limit holds that wait rather than failing; the Drive quota in bytes per organization; workspace terminal idle, reattach and per-worker limits; API rate limits that answer `429` with `Retry-After`; and caps on what one request or one attachment may carry. The [limits guide](limits.md) says what each one is, what it does when it trips, and how to raise it.

## Where to go next

- [Install guide](deploy/install.md): the platform, TLS, upgrades, a worker, the desktop app, GitHub.
- [CLI guide](cli.md): signing in from a terminal, issue commands, personal access tokens.
- [Limits guide](limits.md): budgets, guards, quotas and rate limits.
- [The API and the toolset](api.md): the conventions every operation shares and the capability map of what a person, an agent and a script each do.
- [Rules, context and team memory](context.md), [deliverables and their reviews](deliverables.md), [moving a team between workers](moving-teams.md), and [the inbox and notification rules](inbox.md).
- [Harnesses](harnesses.md) and [the desktop app and the phone](apps.md): what each harness does and how a run is paid for, and the two surfaces M1 proves only by hand.
- [Architecture](architecture.md) and the [ADRs](adr/README.md): how all of the above is built.
