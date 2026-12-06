import { Button } from "@gremlet/ui/components/button";
import { Trans, useLingui } from "@lingui/react/macro";
import { useState } from "react";
import { SafeLink } from "../safe-link";
import { Time } from "./conversation";
import type { Deliverable } from "./queries";

/** The review can be asked only of a deliverable still waiting for it. */
export const awaitingReview = (items: Deliverable[]) =>
  items.filter((item) => item.state === "submitted");

function Address({ url }: { url: string | null | undefined }) {
  if (!url) return null;
  return (
    <SafeLink
      href={url}
      target="_blank"
      className="text-link underline-offset-4 wrap-anywhere hover:underline"
    >
      {url}
    </SafeLink>
  );
}

export function Review({
  item,
  review,
}: {
  item: Deliverable;
  review: (
    id: string,
    decision: "approve" | "request_changes",
    body: string,
  ) => Promise<string | undefined>;
}) {
  const { t } = useLingui();
  const [body, setBody] = useState("");
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string>();
  async function send(decision: "approve" | "request_changes") {
    if (busy) return;
    setBusy(true);
    setProblem(undefined);
    const refused = await review(item.id, decision, body);
    setBusy(false);
    if (refused === undefined) setBody("");
    else setProblem(refused || t`That did not go through. Try again.`);
  }
  return (
    <div className="mt-3 space-y-2" data-review-form>
      <label className="block text-xs text-muted-foreground">
        <Trans>Comment for the team (required to ask for changes)</Trans>
        <textarea
          value={body}
          onChange={(event) => setBody(event.target.value)}
          maxLength={8000}
          rows={3}
          className="mt-1 block w-full rounded-md border border-border bg-background px-2 py-1.5 text-sm text-foreground outline-none focus-visible:ring-2 focus-visible:ring-ring max-[760px]:text-base"
        />
      </label>
      <div className="flex flex-wrap gap-2">
        <Button size="sm" disabled={busy} onClick={() => send("approve")}>
          <Trans>Approve</Trans>
        </Button>
        <Button
          size="sm"
          variant="outline"
          disabled={busy || body.trim() === ""}
          onClick={() => send("request_changes")}
        >
          <Trans>Request changes</Trans>
        </Button>
      </div>
      {problem && (
        <p role="alert" className="text-sm text-status-failed">
          {problem}
        </p>
      )}
    </div>
  );
}

/** The same file, branch or pull request submitted again afterwards. */
const laterOne = (items: Deliverable[], item: Deliverable) =>
  items.find(
    (other) =>
      other.id !== item.id &&
      other.kind === item.kind &&
      other.created_at > item.created_at &&
      ((item.path && other.path === item.path && other.repository_id === item.repository_id) ||
        (item.branch &&
          other.branch === item.branch &&
          other.repository_id === item.repository_id) ||
        (item.pull_request && other.pull_request?.number === item.pull_request.number)),
  );

function Withdraw({
  id,
  withdraw,
}: {
  id: string;
  withdraw: (id: string) => Promise<string | undefined>;
}) {
  const { t } = useLingui();
  const [problem, setProblem] = useState<string>();
  return (
    <div className="mt-2">
      <Button
        size="sm"
        variant="ghost"
        data-withdraw={id}
        onClick={async () => {
          const refused = await withdraw(id);
          setProblem(
            refused === undefined ? undefined : refused || t`That did not go through. Try again.`,
          );
        }}
      >
        <Trans>Withdraw</Trans>
      </Button>
      {problem && (
        <p role="alert" className="text-sm text-status-failed">
          {problem}
        </p>
      )}
    </div>
  );
}

/** What an issue's work produced and where each piece is in its review. */
export function DeliverablesView({
  items,
  review,
  memberName = () => "",
  agentName = () => "",
  onRead,
  withdraw,
}: {
  onRead?: (id: string) => void;
  withdraw?: (id: string) => Promise<string | undefined>;
  memberName?: (id: string) => string;
  agentName?: (id: string) => string;
  items: Deliverable[];
  review: (
    id: string,
    decision: "approve" | "request_changes",
    body: string,
  ) => Promise<string | undefined>;
}) {
  const { t } = useLingui();
  const kinds = {
    pull_request: t`Pull request`,
    branch: t`Branch`,
    document: t`Document`,
    link: t`Link`,
    external_action: t`External action`,
  };
  const states = {
    submitted: t`Waiting for review`,
    approved: t`Approved`,
    changes_requested: t`Changes requested`,
    withdrawn: t`Withdrawn`,
  };
  const decisions = { approve: t`Approved`, request_changes: t`Asked for changes` };
  const contentNote = (item: Deliverable) => {
    if (item.content === "pending")
      return item.kind === "document"
        ? t`The text arrives when this run ends.`
        : t`The commit is recorded when this run ends.`;
    if (item.content === "not_pushed")
      return t`Not pushed. The branch was not on the remote when the run ended, so there is nothing to fetch.`;
    if (item.content === "too_large")
      return t`Larger than 256 KB, so it is not shown here. Its diff is in Changes.`;
    if (item.content === "binary") return t`Not a text file, so it is not shown here.`;
    return undefined;
  };
  if (items.length === 0)
    return (
      <p
        role="status"
        className="px-5 py-10 text-center text-sm text-muted-foreground"
        data-deliverables="none"
      >
        <Trans>Nothing has been submitted for review on this issue yet.</Trans>
      </p>
    );
  return (
    <ul className="flex flex-col divide-y divide-border" data-deliverables="list">
      {items.map((item) => (
        <li
          key={item.id}
          id={`deliverable-${item.id}`}
          data-deliverable={item.id}
          data-deliverable-state={item.state}
          className="px-3 py-4 sm:px-5"
        >
          <div className="flex flex-wrap items-baseline gap-x-2 gap-y-1">
            <span className="text-xs text-muted-foreground">{kinds[item.kind]}</span>
            <h3 className="min-w-0 flex-1 font-medium wrap-anywhere">{item.title}</h3>
            <span className="text-xs font-medium">{states[item.state]}</span>
          </div>
          <dl className="mt-1 space-y-0.5 text-sm text-muted-foreground">
            {item.pull_request && (
              <div>
                <Trans>
                  #{item.pull_request.number} · {item.pull_request.state} ·{" "}
                  <code className="font-mono">{item.pull_request.head_sha.slice(0, 7)}</code>
                </Trans>{" "}
                <Address url={item.pull_request.url} />
              </div>
            )}
            {item.kind === "branch" && item.branch && (
              <div>
                <code className="font-mono wrap-anywhere">{item.branch}</code>
                {item.head_sha && (
                  <code className="ms-2 font-mono">{item.head_sha.slice(0, 7)}</code>
                )}
              </div>
            )}
            {item.kind === "document" && item.path && (
              <div>
                <code className="font-mono wrap-anywhere">{item.path}</code>
              </div>
            )}
            {item.kind === "link" && <Address url={item.url} />}
            {item.kind === "external_action" && (
              <div data-action-at className="flex flex-wrap items-baseline gap-x-2">
                {item.action_at && (
                  <span>
                    <Trans>Done</Trans> <Time at={item.action_at} />
                  </span>
                )}
                {item.url && <Address url={item.url} />}
              </div>
            )}
          </dl>
          <p className="mt-1 text-xs text-muted-foreground" data-submitted-by>
            {item.submitted_by_member_id ? (
              <Trans>
                {memberName(item.submitted_by_member_id)} added it · <Time at={item.created_at} />
              </Trans>
            ) : (
              <Trans>
                {agentName(item.submitted_by_agent_id ?? "")} submitted it ·{" "}
                <Time at={item.created_at} />
              </Trans>
            )}
          </p>
          {contentNote(item) && (
            <p className="mt-1 text-sm text-muted-foreground" data-content={item.content}>
              {contentNote(item)}
            </p>
          )}
          {item.note && (
            <p className="mt-2 text-sm whitespace-pre-wrap wrap-anywhere">{item.note}</p>
          )}
          {item.latest_review && (
            <div
              className="mt-2 rounded-md bg-muted/50 px-3 py-2 text-sm"
              data-latest-review={item.latest_review.decision}
            >
              <p className="text-xs text-muted-foreground">
                {memberName(item.latest_review.reviewer_member_id)} ·{" "}
                {decisions[item.latest_review.decision]} ·{" "}
                <Time at={item.latest_review.created_at} />
              </p>
              {item.latest_review.body && (
                <p className="mt-1 whitespace-pre-wrap wrap-anywhere">{item.latest_review.body}</p>
              )}
            </div>
          )}
          {laterOne(items, item) && (
            <p className="mt-1 text-xs text-muted-foreground" data-later>
              <Trans>A later one was submitted at</Trans>{" "}
              <Time at={(laterOne(items, item) as Deliverable).created_at} />{" "}
              <button
                type="button"
                className="text-link underline-offset-4 hover:underline"
                onClick={() =>
                  window.document
                    .getElementById(`deliverable-${(laterOne(items, item) as Deliverable).id}`)
                    ?.scrollIntoView({ block: "center" })
                }
              >
                <Trans>Show it</Trans>
              </button>
            </p>
          )}
          {item.kind === "document" && item.content === "ready" && onRead && (
            <Button
              size="sm"
              variant="outline"
              className="mt-2"
              data-read-document={item.id}
              onClick={() => onRead(item.id)}
            >
              <Trans>Read</Trans>
            </Button>
          )}
          {item.state === "submitted" &&
            (item.content === "pending" && item.kind === "document" ? (
              <p className="mt-3 text-sm text-muted-foreground">
                <Trans>You can review it when the run ends and the text is here.</Trans>
              </p>
            ) : (
              <Review item={item} review={review} />
            ))}
          {item.state === "submitted" && withdraw && <Withdraw id={item.id} withdraw={withdraw} />}
        </li>
      ))}
    </ul>
  );
}
