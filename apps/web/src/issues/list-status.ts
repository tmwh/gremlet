import type { components } from "@gremlet/api-client";
import { msg } from "@lingui/core/macro";

type Status = components["schemas"]["IssueStatus"];

export const statuses = [
  "backlog",
  "todo",
  "in_progress",
  "in_review",
  "needs_you",
  "blocked",
  "done",
  "canceled",
] as const satisfies readonly Status[];

export const statusLabels = {
  backlog: msg`Backlog`,
  todo: msg`To do`,
  in_progress: msg`In progress`,
  in_review: msg`In review`,
  needs_you: msg`Needs you`,
  blocked: msg`Blocked`,
  done: msg`Done`,
  canceled: msg`Canceled`,
};

export const statusTypeLabels = { open: msg`Open`, closed: msg`Closed` };

export const statusType = {
  backlog: "open",
  todo: "open",
  in_progress: "open",
  in_review: "open",
  needs_you: "open",
  blocked: "open",
  done: "closed",
  canceled: "closed",
} satisfies Record<Status, components["schemas"]["StatusType"]>;

export const statusColors = {
  backlog: "text-status-idle",
  todo: "text-status-idle",
  in_progress: "text-status-working",
  in_review: "text-status-review",
  needs_you: "text-status-needs-you",
  blocked: "text-status-failed",
  done: "text-status-done",
  canceled: "text-status-idle",
} satisfies Record<Status, string>;
