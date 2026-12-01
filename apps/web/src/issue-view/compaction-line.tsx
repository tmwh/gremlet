import { useLingui } from "@lingui/react/macro";
import { Minimize2 } from "lucide-react";

/** The harness compacted the conversation: when, how far it shrank, and the summary it kept. */
export function CompactionLine({
  trigger,
  tokensBefore,
  tokensAfter,
  summary,
  at,
}: {
  trigger: "auto" | "manual" | null;
  tokensBefore: number | null;
  tokensAfter: number | null;
  summary: string;
  at: string;
}) {
  const { i18n, t } = useLingui();
  const what =
    trigger === "auto"
      ? t`The conversation was compacted automatically`
      : trigger === "manual"
        ? t`The conversation was compacted on request`
        : t`The conversation was compacted`;
  const sizes =
    tokensBefore !== null && tokensAfter !== null
      ? t`${i18n.number(tokensBefore)} → ${i18n.number(tokensAfter)} tokens`
      : tokensBefore !== null
        ? t`was ${i18n.number(tokensBefore)} tokens`
        : null;
  const line = (
    <>
      <Minimize2 aria-hidden className="mt-0.5 size-4 shrink-0 text-muted-foreground" />
      <span className="min-w-0 flex-1 wrap-anywhere">
        {what}
        {sizes && <span className="ms-2 text-xs text-muted-foreground tabular-nums">{sizes}</span>}
        {at && (
          <time className="ms-2 text-xs text-muted-foreground" dateTime={at}>
            {i18n.date(new Date(at), { timeStyle: "short" })}
          </time>
        )}
      </span>
    </>
  );
  if (!summary)
    return (
      <p
        data-compaction
        className="flex items-start gap-2 rounded-md bg-muted/50 px-3 py-2 text-sm"
      >
        {line}
      </p>
    );
  return (
    <details data-compaction className="rounded-md bg-muted/50 text-sm">
      <summary className="flex cursor-pointer list-none items-start gap-2 rounded-md px-3 py-2 outline-none focus-visible:ring-2 focus-visible:ring-ring">
        {line}
      </summary>
      <pre className="mx-3 mb-2 max-h-64 overflow-auto font-mono text-xs whitespace-pre-wrap wrap-break-word">
        {summary}
      </pre>
    </details>
  );
}
