import { Trans, useLingui } from "@lingui/react/macro";
import { useState } from "react";
import { countLines, type DiffHunk, type FileChange } from "./file-changes";

const collapsedAt = 12;

function Hunk({ hunk, limit, numbered }: { hunk: DiffHunk; limit: number; numbered: boolean }) {
  const lines = hunk.lines.slice(0, limit);
  return (
    <div data-diff-hunk>
      {hunk.header && (
        <p className="bg-muted/60 px-2 py-0.5 font-mono text-xs break-words text-muted-foreground">
          {hunk.header}
        </p>
      )}
      {lines.length > 0 && (
        <pre className="font-mono text-xs leading-5">
          {lines.map((line, index) => (
            <span
              // biome-ignore lint/suspicious/noArrayIndexKey: lines have no identity of their own
              key={index}
              data-diff-line={line.kind}
              className={
                "flex " +
                (line.kind === "add"
                  ? "bg-diff-add/15"
                  : line.kind === "del"
                    ? "bg-diff-del/15"
                    : "")
              }
            >
              {numbered && (
                <span
                  aria-hidden
                  className="w-9 shrink-0 pe-1 text-end text-muted-foreground tabular-nums select-none"
                >
                  {line.number}
                </span>
              )}
              <span
                aria-hidden
                className={
                  "w-5 shrink-0 text-center select-none " +
                  (line.kind === "add"
                    ? "text-diff-add"
                    : line.kind === "del"
                      ? "text-diff-del"
                      : "text-muted-foreground")
                }
              >
                {line.kind === "add" ? "+" : line.kind === "del" ? "−" : " "}
              </span>
              <span
                data-diff-text
                className="min-w-0 flex-1 pe-2 break-words whitespace-pre-wrap [overflow-wrap:anywhere]"
              >
                {line.text || " "}
              </span>
            </span>
          ))}
        </pre>
      )}
    </div>
  );
}

/** The added and removed lines of a step's changes, as +9 −1. */
export function ChangeCounts({ changes }: { changes: FileChange[] }) {
  let added = 0;
  let removed = 0;
  for (const change of changes) {
    const counts = countLines(change);
    added += counts.added;
    removed += counts.removed;
  }
  return (
    <span className="ms-2 inline-flex gap-1.5 text-xs tabular-nums">
      {added > 0 && <span className="text-diff-add">+{added}</span>}
      {removed > 0 && <span className="text-diff-del">−{removed}</span>}
    </span>
  );
}

/** One file's change as a diff: its path, what happened to it, the added and removed lines. */
export function FileDiff({ change, applied = true }: { change: FileChange; applied?: boolean }) {
  const { t } = useLingui();
  const [all, setAll] = useState(false);
  const { added, removed } = countLines(change);
  const total = change.hunks.reduce((sum, hunk) => sum + hunk.lines.length, 0);
  const numbered = change.hunks.some((hunk) =>
    hunk.lines.some((line) => line.number !== undefined),
  );
  const bodyless = change.kind === "delete";
  const collapsible = !bodyless && total > collapsedAt;
  let budget = collapsible && !all ? collapsedAt : Number.POSITIVE_INFINITY;
  const kinds = {
    edit: t`Edited`,
    create: t`Created`,
    delete: t`Deleted`,
    rename: t`Renamed`,
  };
  const shown = change.hunks.map((hunk) => {
    const limit = Math.min(hunk.lines.length, budget);
    budget -= limit;
    return { hunk, limit };
  });
  return (
    <figure
      className="overflow-hidden rounded-md border border-border bg-background"
      data-file-change={change.kind}
      data-applied={applied}
    >
      <figcaption className="flex flex-wrap items-baseline gap-x-2 gap-y-0.5 border-b border-border bg-muted/40 px-2 py-1 text-xs">
        <span className="font-medium">{kinds[change.kind]}</span>
        <code className="min-w-0 font-mono break-all">{change.path}</code>
        {change.from && (
          <span className="text-muted-foreground">
            <Trans>from</Trans> <code className="font-mono break-all">{change.from}</code>
          </span>
        )}
        <span className="ms-auto flex gap-2 tabular-nums">
          {added > 0 && <span className="text-diff-add">+{added}</span>}
          {removed > 0 && <span className="text-diff-del">−{removed}</span>}
        </span>
        {!applied && <span className="text-muted-foreground">{t`not applied`}</span>}
      </figcaption>
      {change.kind === "edit" && total === 0 && change.hunks.length === 0 && (
        <p className="px-2 py-1 text-xs text-muted-foreground">
          {t`The harness reported that this file changed, not what changed.`}
        </p>
      )}
      {!bodyless && (
        <div className={applied ? "" : "opacity-60"}>
          {shown.map(({ hunk, limit }, index) =>
            limit === 0 && hunk.lines.length > 0 ? null : (
              // biome-ignore lint/suspicious/noArrayIndexKey: hunks have no identity of their own
              <Hunk key={index} hunk={hunk} limit={limit} numbered={numbered} />
            ),
          )}
        </div>
      )}
      {collapsible && (
        <button
          type="button"
          aria-expanded={all}
          onClick={() => setAll(!all)}
          className="w-full border-t border-border px-2 py-1 text-start text-xs text-muted-foreground outline-none hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring"
        >
          {all ? t`Show fewer lines` : t`Show all ${total} lines`}
        </button>
      )}
    </figure>
  );
}
