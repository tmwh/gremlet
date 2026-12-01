import { Button } from "@gremlet/ui/components/button";
import { Trans, useLingui } from "@lingui/react/macro";
import { useState } from "react";
import { Time } from "./conversation";
import type { Deliverable } from "./queries";

/** The review can be asked only of a deliverable still waiting for it. */
export const awaitingReview = (items: Deliverable[]) =>
  items.filter((item) => item.state === "submitted");

/** A link the platform gave is followed only when it is plain http or https. */
export const safeUrl = (value: string | null | undefined) =>
  value && /^https?:\/\//i.test(value) ? value : undefined;

function Address({ url }: { url: string | null | undefined }) {
  const href = safeUrl(url);
  if (!href) return url ? <span className="wrap-anywhere">{url}</span> : null;
  return (
    <a
      href={href}
      target="_blank"
      rel="noreferrer noopener"
      className="text-link underline-offset-4 wrap-anywhere hover:underline"
    >
      {href}
    </a>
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
          className="mt-1 block w-full rounded-md border border-border bg-background px-2 py-1.5 text-sm text-foreground outline-none focus-visible:ring-2 focus-visible:ring-ring"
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

/** What an issue's work produced and where each piece is in its review. */
export function DeliverablesView({
  items,
  review,
  memberName = () => "",
  agentName = () => "",
  onRead,
}: {
  onRead?: (id: string) => void;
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
        </li>
      ))}
    </ul>
  );
}
