# Deliverables and their reviews

A run produces something a person should look at before it counts: a branch pushed to the repository, a document written in it, a pull request, or a link to a page elsewhere. Submitting it as a deliverable is what turns the end of a run into a decision a person makes, and it is why a team can finish work without a person watching it start.

## What a deliverable is

Four kinds:

| Kind | What it names |
| - | - |
| `pull_request` | A pull request the platform opened for the run, or one the team opened another way and submitted with its url. |
| `branch` | A branch the run pushed to the project's repository. |
| `document` | A document file in the repository, such as a Markdown file. |
| `link` | A page outside the platform. |

A pull request the platform opens with `pull_request.create` is a deliverable already — submitting it again would be the same work twice. One opened some other way is submitted with kind `pull_request` and its url, and the issue adopts it and titles it as GitHub does.

A submission carries its content, filled at the end of the run that submitted it from the run's change report: a branch's pushed head, or a document's text before and after. A team's submission therefore reads `content: pending` until the run ends, while a person's submission is filled from the latest report at once. A branch the run never pushed reads `not_pushed`, a document over the size the worker sends reads `too_large`, and a binary file reads `binary` — each of them a fact about the work rather than a failure of the submission, and each one the reviewer sees before deciding.

## What a submission does

A team submits on its own run's issue. Its run then waits on the deliverable, the issue reads **In review**, and a card reaches the inbox of whoever may review it — the issue's responsible member, and any person who can read the issue. Approving merges nothing: a branch waits for a person to merge it, and that is what the reviewer's decision is for.

A reviewer approves, or asks for changes. Either way the body is posted as the reviewer's comment on the issue, the wait resolves, and the team wakes with the decision and the comment — so a request for changes is a message the next run starts from, not a status someone has to notice. Reviews are never silent: a deliverable nobody has decided keeps its wait open and its card in the inbox.

## Reading and withdrawing

`deliverable.list` lists what was submitted on an issue, newest first, with its state and its newest review; `deliverable.get` returns it with every review, newest first, and for a document its raw text and the text it replaces, so a client can render a preview and a diff. Anyone who may read the issue reads either.

A team withdraws what it submitted on its own run's issue, and a person who may read the issue withdraws any. Withdrawing ends the wait without waking the team — the right answer when the work should not have been submitted at all, rather than one a reviewer has to give.

## Where the decisions land

A deliverable's decision is the fourth of the six things a team can wait on, next to a timer, another issue, an answer, an approval and a background command, and it wakes the team the same way the others do. The inbox keeps a card for every review that waits on you and for every review of yours that was decided, and the issue's page shows the same thing. Settings → Approvals decides a different question — which calls need a person before they run — and `docs/api.md` says which of these operations a run's own agent can call and which belong to a person.
