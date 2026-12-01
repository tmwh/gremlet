import { productName } from "@gremlet/domain";

export type PushNotification = {
  title: string;
  options: NotificationOptions & { data: { url: string } };
};

const text = (value: unknown) =>
  typeof value === "string" && value.trim() ? value.trim() : undefined;

function samePath(value: unknown, origin: string) {
  const url = text(value);
  if (!url) return undefined;
  try {
    const target = new URL(url, origin);
    if (target.origin !== origin || target.pathname.startsWith("//")) return undefined;
    return `${target.pathname}${target.search}${target.hash}`;
  } catch {
    return undefined;
  }
}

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
    samePath(payload.url, origin) ??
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
