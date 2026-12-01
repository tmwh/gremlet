import { Trans, useLingui } from "@lingui/react/macro";
import { useRuleAt } from "../company/teams/context-queries";
import type { Approval } from "./requests";

type Line = { op: " " | "+" | "-"; text: string };

// A line diff by longest common subsequence: rule texts are short, so the quadratic table is fine.
export function lineDiff(before: string, after: string): Line[] {
  const a = before ? before.split("\n") : [];
  const b = after ? after.split("\n") : [];
  const width = b.length + 1;
  const common = new Array<number>((a.length + 1) * width).fill(0);
  const at = (i: number, j: number) => common[i * width + j] ?? 0;
  for (let i = a.length - 1; i >= 0; i--)
    for (let j = b.length - 1; j >= 0; j--)
      common[i * width + j] =
        a[i] === b[j] ? at(i + 1, j + 1) + 1 : Math.max(at(i + 1, j), at(i, j + 1));
  const lines: Line[] = [];
  let i = 0;
  let j = 0;
  while (i < a.length || j < b.length) {
    if (i < a.length && j < b.length && a[i] === b[j]) {
      lines.push({ op: " ", text: a[i] ?? "" });
      i++;
      j++;
    } else if (i < a.length && (j === b.length || at(i + 1, j) >= at(i, j + 1))) {
      lines.push({ op: "-", text: a[i] ?? "" });
      i++;
    } else {
      lines.push({ op: "+", text: b[j] ?? "" });
      j++;
    }
  }
  return lines;
}

const record = (value: unknown) =>
  value && typeof value === "object" ? (value as Record<string, unknown>) : {};

// What a team's proposed rule change does, as a diff of the rule text against the version it was
// proposed on.
export function RuleChange({
  approval,
}: {
  approval: Pick<Approval, "operation" | "arguments" | "base">;
}) {
  const { t } = useLingui();
  const input = record(approval.arguments);
  const base = record(approval.base);
  const baseVersion = typeof base.version === "number" ? base.version : undefined;
  const ruleId =
    (typeof base.rule_id === "string" ? base.rule_id : undefined) ??
    (typeof input.rule_id === "string" ? input.rule_id : undefined);
  const rollback = approval.operation.endsWith("rollback");
  const archive = approval.operation.endsWith("archive");
  const rollbackTo = rollback && typeof input.version === "number" ? input.version : undefined;
  const before = useRuleAt(ruleId, baseVersion);
  const restored = useRuleAt(rollbackTo ? ruleId : undefined, rollbackTo);
  const key =
    (typeof input.key === "string" ? input.key : undefined) ?? before.data?.key ?? t`rule`;
  const old = before.data?.version.body ?? "";
  const next = archive
    ? ""
    : rollbackTo
      ? (restored.data?.version.body ?? old)
      : typeof input.body === "string"
        ? input.body
        : "";
  const loading = (baseVersion && !before.data) || (rollbackTo && !restored.data);
  const lines = lineDiff(old, next);

  return (
    <div className="grid gap-2" data-rule-change>
      <p className="text-sm">
        {archive ? (
          <Trans>
            Archive <code className="font-mono text-xs">{key}</code>: it reaches no agent from the
            next run.
          </Trans>
        ) : rollbackTo ? (
          <Trans>
            Roll <code className="font-mono text-xs">{key}</code> back to v{rollbackTo}.
          </Trans>
        ) : baseVersion ? (
          <Trans>
            Change <code className="font-mono text-xs">{key}</code>, now v{baseVersion}.
          </Trans>
        ) : (
          <Trans>
            New rule <code className="font-mono text-xs">{key}</code>.
          </Trans>
        )}
      </p>
      {!loading && lines.length > 0 && (
        <pre
          data-diff
          className="max-h-72 overflow-auto rounded-lg bg-muted px-3 py-2 font-mono text-xs whitespace-pre-wrap wrap-anywhere"
        >
          {lines.map((line, index) => (
            <span
              // biome-ignore lint/suspicious/noArrayIndexKey: the lines of a diff have no identity
              key={index}
              data-op={line.op === " " ? "same" : line.op === "+" ? "added" : "removed"}
              className={
                line.op === "+"
                  ? "block bg-primary/10"
                  : line.op === "-"
                    ? "block bg-destructive/10 line-through decoration-destructive/40"
                    : "block text-muted-foreground"
              }
            >
              {line.op} {line.text}
              {"\n"}
            </span>
          ))}
        </pre>
      )}
      <p className="text-xs text-muted-foreground">
        <Trans>An agent can propose a rule. It takes effect only when a person approves it.</Trans>
      </p>
    </div>
  );
}
