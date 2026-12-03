# Moving a team between workers

A team runs where its worker is, and its worker is a machine you can change. Moving a team, or one issue, to another worker or a pool is one operation with a preflight, a staged move, and a state you can read at every step — because the work has to be somewhere at each one.

## What moves

A team moves every open issue of it and its later runs; an issue moves on its own. The target is a worker or a pool. A pool means the next worker of it that can take the team, in the order the placement rules give.

One move at a time per team: a second is refused while the first is going. The issue's own move and its team's never run at once.

## Preflight first

`relocation.preflight` says what a move would do now, and every cause that keeps it from going ahead, each with the action that clears it:

- the target lacks a credential for the team's harness, or the organization has none for it;
- the target does not offer the harness the way the team needs it;
- the target is away;
- the target is not a worker the placement rules let the team use, such as a pool that does not hold it;
- a checkout is in the middle of a merge or a rebase;
- the checkout on the source is shared with work that does not move.

It also lists each issue's worker, run, session and checkpoint, what the target already holds of the repositories, and what travels and what stays behind. Preflight changes nothing, and starting a move that preflight refuses is refused with the same cause rather than half done.

## The move

| State | What is happening |
| - | - |
| `waiting_credential` | The target has no credential for the team's harness. A manual-step ask goes to whoever can sign the target in or set the organization's key, and the move goes on by itself once a credential is there. Nothing has moved. |
| `prefetching` | The target fetches the project's repositories while the issues keep running where they are. A large repository is fetched blobless and sparse as the workspace policy says, once per worker, so an issue's first run on the target does not start cold. |
| `cutting` | A hold stops the runs, each issue's workspace is checkpointed on its worker — or taken from its last checkpoint when its worker is away — and the target is set. |
| `done` | Each issue restores on the target at its next run, with its session and workspace. |
| `failed` | Nothing moved, and the detail says why. |
| `cancelled` | A person cancelled it before the cut-over. |

From the next run after `done`, the team's context is the same as it was, because rules are compiled per run and memory travels with the team. That is what makes the move invisible to the work: the team does not lose what it learned or what it was told.

## When it goes wrong

Ask for a cancel before the cut-over — a move waiting for a credential, or fetching on the target — and its ask is withdrawn and nothing has moved. A cut-over that has begun finishes, or fails as a whole; it does not stop half way, because half of a team's issues on each worker is not a state anyone can reason about.

An owner or admin can end a cut-over by hand with a force when it does not get anywhere: the move fails, the moving hold goes, nothing changes place, and each stopped run goes on where it was. Nothing is lost by it, and the team is where it started.

## Reading it

`relocation.get` returns a move with its state, what it waits for or why it failed, what the platform's copies lack when a worker was away, and for each issue its checkpoint, its stopped run, when the target restored it, and whether the source still holds a copy. `relocation.list` lists the moves of a team, or the moves that took an issue — its own and its team's — newest first.

A source keeps its copy until the target has restored the issue, or for seven days after the cut-over, whichever comes first. When a worker was away through part of a move, an issue's workspace may come from its last checkpoint instead of from the worker itself; the issue's page says so, and `issue.session` lists what the issue has, with the leftover checkpoints a person can take or discard.

## Why work waits

While a move is cutting over, its hold is `moving`, and `hold.list` and the issue's own status say so: the run starts when the move is done. A move that fails releases its hold with the move, and a cancelled one releases it with nothing moved. Nothing else about the issue changes — its key, its comments and its transcript stay with it, because the issue is the same issue wherever its team runs.

Who may move is the `workers` scope, elevated: the responsible member of the team, or an owner or admin. The same scope reads preflight and lists moves, and `docs/api.md` says which operations need it.
