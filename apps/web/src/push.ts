import { productName } from "@gremlet/domain";
import { safeHref } from "./safe-link";

export type PushNotification = {
  title: string;
  options: NotificationOptions & { data: { url: string } };
};

const text = (value: unknown) =>
  typeof value === "string" && value.trim() ? value.trim() : undefined;

// A link from data as a path on this origin, or undefined when safeHref refuses it or it
// leads elsewhere.
export function ownPath(value: unknown, origin: string) {
  const target = safeHref(text(value), origin);
  if (!target) return undefined;
  const url = new URL(target);
  if (url.origin !== origin || url.pathname.startsWith("//")) return undefined;
  return `${url.pathname}${url.search}${url.hash}`;
}

// A push carries the kind, the issue's key, the title and the path to open, never the text
// of a question, an error or a comment.
export function notificationFromPush(body: string | undefined, origin: string): PushNotification {
  let payload: Record<string, unknown> = {};
  try {
    const parsed: unknown = JSON.parse(body ?? "{}");
    if (parsed && typeof parsed === "object" && !Array.isArray(parsed))
      payload = parsed as Record<string, unknown>;
  } catch {
    payload = {};
  }
  const issue = text(payload.issue);
  const url =
    ownPath(payload.url, origin) ??
    (issue ? `/issues?issue=${encodeURIComponent(issue)}` : "/inbox");
  return {
    title: text(payload.title) ?? productName,
    options: {
      body: issue,
      tag: issue ? `issue:${issue}` : text(payload.kind),
      icon: "/pwa-192x192.png",
      data: { url },
    },
  };
}
