import type { Notification } from "../inbox/notifications-api";
import { needsYou } from "../inbox/notifications-api";

/** What the shell is told: at most this many asks, newest first. */
export const maxAsks = 5;

export interface AttentionReport {
  asks: { id: string; key: string; title: string }[];
  count: number;
  working: number;
}

/** The open asks that are about an issue, the count behind the badge, and the issues being worked on. */
export function attentionReport(
  notifications: Notification[],
  count: number,
  working: number,
): AttentionReport {
  return {
    asks: notifications
      .filter((notification) => needsYou(notification) && notification.issue)
      .slice(0, maxAsks)
      .map((notification) => ({
        id: notification.id,
        key: notification.issue?.key ?? "",
        title: notification.title,
      })),
    count,
    working,
  };
}

const issueKey = /^[A-Z][A-Z0-9]{0,9}-\d{1,9}$/;

/** An issue key from the shell, or nothing for anything else. */
export function asIssueKey(value: unknown): string | undefined {
  return typeof value === "string" && issueKey.test(value) ? value : undefined;
}
