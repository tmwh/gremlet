# Limits in Gremlet

Gremlet bounds what a team can spend, what one run can do, and what an instance keeps, so that a mistake costs minutes rather than a weekend. Every bound below is either a default you can change or a cap that states itself when it trips; nothing fails silently, and every refusal names the reason, the scope, and usually the action that clears it.

The two settings screens that change most of this are Settings → Run guards (per organization, narrowed per team) and the Usage page (budgets and prices). The rest are settings of the deployment, listed in [deploy/README.md](../deploy/README.md#settings).

## Budgets

A budget is one metric, one period, and one scope. The metrics are **tokens**, **run seconds**, **runs** and **cost**; the periods are **day**, **week**, **month** and **total**; the scope is the whole organization, a project, a team, or a single issue. A run counts against every budget that covers it, so a project's budget and its team's budget both apply, and the smaller remaining allowance wins.

When a budget is used up it holds its scope: runs inside it are stopped and nothing new is dispatched there until the limit is raised or the period ends. A run-count budget is the exception — it only keeps new runs from starting, because stopping work to save a run count costs more than the count is worth. Raising the limit above what has been used releases the hold and resumes each issue it stopped, so the fix for a spent budget is a new number rather than a new issue.

Two metrics, tokens and run seconds, are also handed to the worker as the run starts, so a worker that loses its connection still stops itself before it can spend past the budget without hearing from the platform. Cost budgets need prices: the Usage page's model price table is what turns tokens into money, and a model with no price contributes nothing to a cost budget until one is set.

## Run guards

Run guards keep one issue, or one team, from spinning. The organization sets them and a team may narrow them; where both set a value, the smaller one holds.

| Guard | Default | What it does |
| - | - | - |
| Runs one issue may start in an hour | 12 | Past it, the issue waits for the window rather than failing. A person's own action on the issue is never held by it. |
| Runs one team may start in an hour | 60 | The same, for everything the team starts. |
| Consecutive runs without progress | 5 | After this many runs that changed nothing a person can see, the issue is held and says so, instead of starting a sixth. |
| First wait after a failed start | 30 s | Doubles with each failure. |
| Longest wait between attempts | 30 min | The backoff never grows past this. |
| Attempts a run gets | 5 | Past it the run ends failed, with the reason on the issue. |

A run counts as progress when it writes something a person can see: a status change, a comment, a new issue, a deliverable, or an ask. That is why the no-progress hold is worth more than it looks — a team that keeps starting and producing nothing stops on its own, and a person releases it when they have said what to do differently.

## Why a team's next run waits

An issue assigned to a team starts as soon as the team can take it. When it cannot, the issue says which of these is true, and usually which one action clears it:

- **The run caps or the no-progress hold** above: the issue waits for the window, or waits for a person.
- **A budget**: the scope is held until the limit is raised or its period ends.
- **A pause**: someone stopped the issue, its project, its team or the organization. Nothing runs inside a pause until it is released, and the workspace's resume control releases the pauses people placed.
- **No credential**: no worker the run may use has a login for the team's harness that can serve it, and the organization has no key for it. Sign the worker in, or set the organization's key.
- **A subscription at its limit**: every credential that could pay for the run is used up, and the issue shows when the limit resets. Gremlet waits rather than failing, and it does not move the run to another subscription login of the same provider — a limited login means the work waits, not that it borrows someone else's plan.
- **No worker, or the worker is away**: no worker the run may use offers the harness the way the team needs it, or the worker the team is pinned to is offline. The run starts when one is back.
- **The team is busy**: the issue waits its turn behind the team's own work, and shows its place in the queue.

## What one run may write

The toolset is what a team uses to change things, and it is rate-limited so that a confused agent cannot rewrite an organization in a loop:

| Cap | Value |
| - | - |
| Issues one run may create | 50 |
| Comments one run may write | 200 |
| Writing calls of any kind, one run | 500 |
| Writing calls a team's runs may make in an hour | 1000 |

A cap refuses the call with a message that says how to continue: end the run with a report and let the next one start a fresh count. These are per-run and per-team counters, not a limit on how much work an organization can do.

## Approvals and asks

A call that a gate policy sends to a person waits as an approval with its exact arguments and a hash of them; nothing else can be approved in its place. An approval expires after seven days if nobody decides it, and an approach that was approved once is not approved again — the next identical call asks again. A team's own asks — a question, a secret, a step only a person can do — stay open until they are answered or withdrawn, and the run waits on them.

## Payload sizes

| What | Cap |
| - | - |
| A file attached to an issue or a comment | 10 MiB |
| One write into a Drive | 10 MiB |
| A file the platform accepts from a worker | 8 MiB |
| One instruction file read from a repository | 40 KiB |
| A session checkpoint manifest | 4 MiB, 65,536 chunks |
| A password | 10 to 1024 characters |
| Asks listed at once | 200 |

## The Drive

A Drive keeps every version of every file, so it grows with use. `GREMLET_DRIVE_QUOTA_MIB` caps what each organization's Drives may hold, counting the content of the versions each Drive keeps once: a file rewritten ten times with different content counts ten times, content shared by several versions counts once in that Drive, the same content in two Drives counts twice, and deleting a file frees nothing because its versions stay restorable. Unset, there is no quota. A write past it is refused with `drive_full`, which tells an owner or admin how much is used and what the quota is. Raise the quota and restart the server to let writes continue.

## Workspace terminals

A live terminal in a team's workspace is a connection the platform keeps open on a worker, so it is bounded four ways:

| Setting | Default | Meaning |
| - | - | - |
| `GREMLET_TERMINAL_IDLE_MINUTES` | 30 | A terminal nothing goes through for this long is closed. |
| `GREMLET_TERMINAL_GRACE_SECONDS` | 60 | A terminal whose connection dropped waits this long for a reattach. |
| `GREMLET_TERMINAL_LIMIT_PER_MEMBER` | 3 | Open terminals per member. |
| `GREMLET_TERMINAL_LIMIT_PER_WORKER` | 10 | Open terminals per worker. |

## Request rate limits

Sign-in and invitation links are the two places where guessing is worth trying, so both are limited by account and by address. Failed sign-ins for one account count up to 10 in a 15-minute window, and from one address up to 50; past either, the instance answers `429 rate_limited` with a `Retry-After` header until the oldest failure ages out. Invitation links are counted the same way, so a wrong password does not let someone grind a link. A successful request is never answered this way, and an ordinary API call has no limit beyond the caps above.

## What a worker allows

A worker bounds its own work as well, because it is the machine that pays for it: the most attempts it runs at once, the reconnect backoff, and, in container mode, the CPUs, memory and process count of each attempt's container. `gremlet worker run --max-attempts` sets the first; `--runtime container --cpus --memory-mb --pids` sets the rest. A shared worker must use containers, which is what keeps one team's work out of another's files.

## M1 scope decisions

See the [other first-release limits](release.md#known-limits-of-the-first-release).

- **Mixed repository access (December 7, 2026).** Give a team write access only where it should change code. In a run with both write and read repositories, the read checkout can be changed locally, including by creating commits and branches. The run gets no push credential for that repository and cannot open or change a pull request on it, so those changes cannot leave the worker through Gremlet's GitHub integration. Per-checkout enforcement comes after M1; a run with only read repositories still uses the reader path.

## What is not limited

There is no organization-wide cap on how many issues, teams, runs or members an instance holds, and no limit on how many workers connect. Those are bounded by the machine they run on and by the budgets you set. If you need one, the budget on cost or run seconds is the tool: it stops work at the scope you name rather than at a count nobody chose.
