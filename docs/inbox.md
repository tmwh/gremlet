# The inbox and notification rules

The inbox is where a person hears from teams: a question, a request for approval, a deliverable waiting for review, a run that needs you, an issue held because it stopped making progress, a budget that ran out. It is one list per person across the organization, the same on the web, the desktop app and the phone, and marking something read on one shows on all of them because read state is kept on the server.

## What lands in it

| Kind | When |
| - | - |
| An ask | A team asks you a question, for a secret, or for a step only a person can do. It stays open until you answer it or it is withdrawn. |
| An approval | A call waits for your decision on an issue you are responsible for, with its exact arguments and their hash. |
| A deliverable | Something was submitted for your review on an issue you can see, or a review of yours was decided. |
| A mention | Someone mentioned you in a comment. |
| A run that failed, or needs you | On an issue you are responsible for, a run failed or ended as `needs_you`. |
| A run a worker refused to start | The worker's disk was too full, or its container could not start. |
| An issue the orchestrator held | The team stopped making progress, or a pause or a move holds it. |
| A budget | For owners and admins, a budget crossed a threshold or ran out. |

Each notification says whether it asks you to act, when you read it, and when its cause was settled and by whom — the thing it is about, the team that raised it, and the parts of its title a client words for itself, so the same notification reads in every language the clients speak.

Three filters: **unread**, **action_required** (what asks you to act and is not settled yet), and **updates** (what asks nothing, or is settled). `notification.count` returns the unread count, the action-required count, and the unread among the updates, which is what a badge shows.

**Marking read does not settle anything.** A card you have read stays in `action_required` until the thing it asks is answered or its cause is settled — an approval decided, an ask answered, a review given, a hold released, a budget raised. That is the rule that keeps an inbox honest: reading is not doing. You can mark one notification read or unread, or all of them, or those raised at or before a moment.

## Notification rules

Which kinds also reach your browsers and devices is yours, under Settings → Notifications. Until you set anything they are the defaults: **what asks you to act**. The inbox keeps every kind either way — the rules decide what also pushes, not what is kept. A change applies to notifications raised from now on, and setting the rules back to null returns you to the defaults.

Four kinds are worth pushing and the rest are worth keeping quiet: an ask, an approval, a deliverable waiting for your review, and a run that failed or needs you. A mention and a budget crossing a threshold are the two an owner or an admin usually wants on a phone as well.

## Web push

A browser or device subscribes with the instance's VAPID public key from `push.public_key`: the uncompressed P-256 key, base64url without padding, which the browser passes as `applicationServerKey`. The instance makes its key pair on first use and keeps the private key as an instance secret; pushes go straight from the instance to the browser's push service, with no relay.

A subscription carries what the browser's `PushSubscription.toJSON()` gives, an optional label, and it is yours: at most thirty per member. Registering the same endpoint again keeps the subscription, takes the new keys and label, and clears its failures; an endpoint another member registered is removed from their devices and becomes yours. An endpoint at a loopback, private, link-local, or reserved address is refused, so a subscription cannot be used to reach into the instance's own network. Deleting one stops push to that device, which is what signing out on it should do.

`push_subscription.list` shows your browsers and devices with when a push last reached each and how many failed since. Endpoints and keys are never returned — the list names a device, not a way to reach it.

## From a team's side

A team does not read its inbox; it asks and waits. An ask it places is an inbox card for the issue's responsible member, and an approval is a card for whoever may decide it; when either is answered, the issue wakes with the answer or the decision and the comment the person wrote. The same path carries a deliverable's review: the team submits, the card reaches the reviewer, the decision wakes the team. `docs/deliverables.md` has the whole of that, and `docs/moving-teams.md` has the manual-step ask a move places when the target needs a credential.
