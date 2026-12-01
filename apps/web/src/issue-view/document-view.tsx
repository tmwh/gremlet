import { Button } from "@gremlet/ui/components/button";
import { Trans, useLingui } from "@lingui/react/macro";
import { type ReactNode, useMemo, useState } from "react";
import type { ChangeDocument } from "./changes-model";
import { Time } from "./conversation";
import { Review } from "./deliverables-view";
import { FileDiff } from "./diff-view";
import { Markdown, MarkdownChanges } from "./markdown";
import { countMarks, diffBlocks, hasRawMarkup, isMarkdown, parseBlocks } from "./markdown-model";
import type { Deliverable, DeliverableDetail } from "./queries";
import { diffLists, sourceChange } from "./text-diff";

type Mode = "document" | "changes" | "source";

type Props = {
  detail: DeliverableDetail;
  items: Deliverable[];
  review: (
    id: string,
    decision: "approve" | "request_changes",
    body: string,
  ) => Promise<string | undefined>;
  onBack: () => void;
  onOpen: (id: string) => void;
  memberName: (id: string) => string;
  agentName: (id: string) => string;
};

function PlainChanges({ before, after }: { before: string; after: string }) {
  const lines = (text: string) => (text === "" ? [] : text.replace(/\n$/, "").split("\n"));
  const ops = diffLists(lines(before), lines(after));
  return (
    <pre data-plain="changes" className="font-serif text-sm whitespace-pre-wrap wrap-anywhere">
      {ops.map((step, index) => (
        <span
          // biome-ignore lint/suspicious/noArrayIndexKey: lines have no identity of their own
          key={index}
          data-plain-line={step.op}
          className={
            step.op === "add"
              ? "block border-s-2 border-diff-add ps-2 underline"
              : step.op === "del"
                ? "block text-diff-del line-through"
                : "block"
          }
        >
          {step.value || " "}
        </span>
      ))}
    </pre>
  );
}

/** A document's text read as a page, as a rendered diff, and as a file diff. */
export function DocumentReader({
  path,
  before,
  text,
  empty,
  emptyKey,
  above,
}: {
  path: string;
  before: string | null;
  text: string | null;
  empty: string;
  emptyKey?: string;
  above?: ReactNode;
}) {
  const { t } = useLingui();
  const [mode, setMode] = useState<Mode>("document");
  const ready = text !== null;
  const markdown = isMarkdown(path);
  const parsed = useMemo(
    () => (text !== null && markdown ? parseBlocks(text) : []),
    [text, markdown],
  );
  const changes = useMemo(
    () =>
      text !== null && markdown && before !== null ? diffBlocks(parseBlocks(before), parsed) : [],
    [text, markdown, before, parsed],
  );
  const counts = countMarks(changes);
  const unchanged = before !== null && before === text;
  const modes: [Mode, string][] = [
    ["document", t`Document`],
    ["changes", t`What changed`],
    ["source", t`Source`],
  ];
  return (
    <>
      <div role="tablist" aria-label={t`View`} className="mt-3 flex gap-1">
        {modes.map(([id, label]) => (
          <Button
            key={id}
            role="tab"
            size="sm"
            variant={mode === id ? "secondary" : "ghost"}
            aria-selected={mode === id}
            disabled={id !== "document" && !ready}
            data-document-mode={id}
            onClick={() => setMode(id)}
          >
            {label}
          </Button>
        ))}
      </div>
      {above}
      {!ready || text === null ? (
        <p className="mt-4 text-sm text-muted-foreground" data-document-empty={emptyKey}>
          {empty}
        </p>
      ) : (
        <div className="mt-3">
          {markdown && hasRawMarkup(text) && mode !== "source" && (
            <p className="mb-2 text-xs text-muted-foreground" data-document-raw>
              <Trans>Some markup in this file is shown as text.</Trans>
            </p>
          )}
          {mode === "document" &&
            (markdown ? (
              <Markdown blocks={parsed.map((entry) => entry.block)} />
            ) : (
              <pre
                data-plain="document"
                className="font-serif text-sm whitespace-pre-wrap wrap-anywhere"
              >
                {text}
              </pre>
            ))}
          {mode === "changes" &&
            (before === null ? (
              <p className="text-sm text-muted-foreground" data-document-nochange="new">
                <Trans>New document. There is no earlier text to compare.</Trans>
              </p>
            ) : unchanged ? (
              <p className="text-sm text-muted-foreground" data-document-nochange="same">
                <Trans>The text is the same as before.</Trans>
              </p>
            ) : markdown ? (
              <>
                <p className="mb-2 text-xs text-muted-foreground" data-document-counts>
                  <Trans>
                    {counts.changed} changed, {counts.added} added, {counts.removed} removed since
                    the text it replaces.
                  </Trans>
                </p>
                <MarkdownChanges blocks={changes} />
              </>
            ) : (
              <PlainChanges before={before} after={text} />
            ))}
          {mode === "source" && <FileDiff change={sourceChange(path, before, text)} />}
        </div>
      )}
    </>
  );
}

/** A document deliverable read in the browser: as submitted, with what changed, and as a file diff. */
export function DocumentView({
  detail,
  items,
  review,
  onBack,
  onOpen,
  memberName,
  agentName,
}: Props) {
  const { t } = useLingui();
  const { deliverable, document } = detail;
  const text = document?.preview ?? null;
  const before = document?.before ?? null;
  const ready = document?.state === "ready" && text !== null;
  const later = items.find(
    (other) =>
      other.id !== deliverable.id &&
      other.kind === "document" &&
      other.path === deliverable.path &&
      other.created_at > deliverable.created_at,
  );
  const states = {
    submitted: t`Waiting for review`,
    approved: t`Approved`,
    changes_requested: t`Changes requested`,
    withdrawn: t`Withdrawn`,
  };
  const notShown = {
    pending: t`The text arrives when this run ends.`,
    not_pushed: t`Not pushed. The branch was not on the remote when the run ended, so there is nothing to fetch.`,
    too_large: t`Larger than 256 KB, so it is not shown here. Its diff is in Changes.`,
    binary: t`Not a text file, so it is not shown here.`,
    ready: t`There is no text to show.`,
  };
  return (
    <section className="px-3 py-4 sm:px-5" data-document-view={deliverable.id}>
      <Button size="sm" variant="ghost" onClick={onBack} data-document-back>
        <Trans>Back to the issue</Trans>
      </Button>
      <header className="mt-2">
        <h2 className="font-medium wrap-anywhere">
          <code className="font-mono">{document?.path ?? deliverable.path}</code>
        </h2>
        <p className="mt-1 text-xs text-muted-foreground">
          {document?.commit && (
            <Trans>
              at <code className="font-mono">{document.commit.slice(0, 7)}</code> ·{" "}
            </Trans>
          )}
          {deliverable.submitted_by_member_id ? (
            <Trans>
              {memberName(deliverable.submitted_by_member_id)} added it ·{" "}
              <Time at={deliverable.created_at} />
            </Trans>
          ) : (
            <Trans>
              {agentName(deliverable.submitted_by_agent_id ?? "")} submitted it ·{" "}
              <Time at={deliverable.created_at} />
            </Trans>
          )}{" "}
          · <span className="font-medium">{states[deliverable.state]}</span>
        </p>
      </header>
      {deliverable.state === "submitted" &&
        (ready ? (
          <Review item={deliverable} review={review} />
        ) : (
          <p className="mt-3 text-sm text-muted-foreground">
            <Trans>You can review it when the run ends and the text is here.</Trans>
          </p>
        ))}
      <DocumentReader
        path={document?.path ?? deliverable.path ?? ""}
        before={before}
        text={ready ? text : null}
        empty={notShown[document?.state ?? "pending"]}
        emptyKey={document?.state}
        above={
          later && (
            <p className="mt-2 text-sm text-muted-foreground" data-document-later>
              <Trans>This is the text as submitted. A later run changed the file.</Trans>{" "}
              <Button size="sm" variant="link" onClick={() => onOpen(later.id)}>
                <Trans>Open the newer one</Trans>
              </Button>
            </p>
          )
        }
      />
    </section>
  );
}

/** A changed document, read from a run's report: what the file said and what it says now. */
export function ChangedDocumentView({
  document,
  onBack,
}: {
  document: ChangeDocument;
  onBack: () => void;
}) {
  const { t } = useLingui();
  const labels = {
    added: t`added`,
    modified: t`changed`,
    deleted: t`deleted`,
    renamed: t`renamed`,
    copied: t`copied`,
    type_changed: t`type changed`,
    untracked: t`new, not tracked`,
  };
  return (
    <section className="px-3 py-4 sm:px-5" data-changed-document={document.path}>
      <Button size="sm" variant="ghost" onClick={onBack} data-document-back>
        <Trans>Back to the changes</Trans>
      </Button>
      <header className="mt-2">
        <h2 className="font-medium wrap-anywhere">
          <code className="font-mono">
            {document.old_path ? document.old_path + " → " + document.path : document.path}
          </code>
        </h2>
        <p className="mt-1 text-xs text-muted-foreground">
          {labels[document.status]} ·{" "}
          {document.scope === "committed" ? t`Committed` : t`Not committed`}
        </p>
      </header>
      <DocumentReader
        path={document.path}
        before={document.before ?? null}
        text={document.after ?? null}
        empty={t`This file was deleted. There is no text after the change.`}
        emptyKey="deleted"
      />
    </section>
  );
}
