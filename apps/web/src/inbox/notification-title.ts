import type { I18n } from "@lingui/core";
import { msg } from "@lingui/core/macro";
import { blockedSentences } from "../issue-view/composer";
import type { Notification } from "./notifications-api";

type Parts = NonNullable<Notification["parts"]>;
type Budget = Extract<Parts, { kind: "budget_exhausted" }>["budget"];

const metrics = {
  tokens: msg`tokens`,
  run_seconds: msg`run-time`,
  runs: msg`runs`,
  cost: msg`cost`,
} satisfies Record<Budget["metric"], ReturnType<typeof msg>>;

const periods = {
  day: msg`daily`,
  week: msg`weekly`,
  month: msg`monthly`,
  total: msg`total`,
} satisfies Record<Budget["period"], ReturnType<typeof msg>>;

const holds = {
  stopped: msg`The issue is held after a run was stopped: release the hold to resume it`,
  paused: msg`The issue is held while it is paused: release the hold to resume it`,
  budget: msg`The issue is held by a budget: raise it or release the hold to resume it`,
  no_progress: msg`The issue is held: its runs made no progress. Release the hold to resume it`,
  moving: msg`The issue is held while its work moves to another worker; it resumes there once the move is done`,
} satisfies Record<Extract<Parts, { kind: "hold" }>["reason"], ReturnType<typeof msg>>;

// A card's title, led by the name of the team that raised it when a team did.
export function notificationTitle(notification: Notification, i18n: I18n, raiser?: string): string {
  const subject = cardSubject(notification, i18n);
  return raiser ? i18n._(msg`${raiser} · ${subject}`) : subject;
}

// A tool call's summary names the tool before its arguments: a title names the tool, and the card
// under it shows the whole call.
function briefly(summary: string) {
  const line = summary.split(/ \{|\n/, 1)[0]?.trim() || summary;
  if (line.length <= 80) return line;
  const space = line.lastIndexOf(" ", 79);
  return `${line.slice(0, space > 40 ? space : 79)}…`;
}

// What a card is about, worded in the reader's language from its parts. A card raised before
// cards had parts keeps the English title the server wrote.
function cardSubject(notification: Notification, i18n: I18n): string {
  const parts = notification.parts;
  if (!parts) return notification.title;
  const scope = (budget: Budget) => budget.scope_name ?? i18n._(msg`the organization`);
  const limit = (budget: Budget) =>
    i18n._(msg`its ${i18n._(periods[budget.period])} ${i18n._(metrics[budget.metric])} limit`);
  switch (parts.kind) {
    case "ask":
      return parts.ask === "secret"
        ? i18n._(msg`Provide a secret: ${parts.prompt}`)
        : parts.ask === "manual_step"
          ? i18n._(msg`Do a step: ${parts.prompt}`)
          : i18n._(msg`Answer: ${parts.prompt}`);
    case "approval":
      return i18n._(msg`Approve or deny: ${briefly(parts.summary)}`);
    case "review_requested":
      return i18n._(msg`Review: ${parts.deliverable}`);
    case "review_decided":
      return parts.decision === "approve"
        ? i18n._(msg`Approved: ${parts.deliverable}`)
        : i18n._(msg`Changes requested: ${parts.deliverable}`);
    case "mention":
      return i18n._(msg`Mentioned: ${parts.comment}`);
    case "run_failed":
      return parts.said ? i18n._(msg`A run failed: ${parts.said}`) : i18n._(msg`A run failed`);
    case "run_needs_you":
      return i18n._(msg`A run needs you: ${parts.reason}`);
    case "assignment_refused":
      return i18n._(
        msg`A worker refused to start the run: ${i18n._(blockedSentences[parts.reason])}`,
      );
    case "budget_threshold":
      return i18n._(
        msg`Budget of ${scope(parts.budget)} at ${parts.threshold}% of ${limit(parts.budget)}`,
      );
    case "budget_exhausted":
      return i18n._(
        msg`Raise the budget of ${scope(parts.budget)}: ${limit(parts.budget)} is used up`,
      );
    case "hold":
      return i18n._(holds[parts.reason]);
    case "stuck":
      return parts.issue
        ? i18n._(msg`${parts.issue} cannot run, and your issue waits on it: ${parts.text ?? ""}`)
        : i18n._(msg`An issue you cannot see cannot run, and your issue waits on it`);
  }
}
