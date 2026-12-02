import { createApiClient } from "@gremlet/api-client";
import { useQuery } from "@tanstack/react-query";
import { useCallback, useState } from "react";
import type { ApiSession } from "../api-session";
import { useCompany } from "../company/queries";
import { companyKey } from "../company/scope";
import { usePushSubscriptions } from "./notifications-api";

// Where this browser keeps the id of the subscription it holds for one member.
export const pushStorageKey = (scope: readonly unknown[] | null) =>
  `gremlet.push.${JSON.stringify(scope)}`;

async function browserSubscription() {
  if (!("serviceWorker" in navigator)) return null;
  const registration = await navigator.serviceWorker.getRegistration();
  return (await registration?.pushManager?.getSubscription()) ?? null;
}

// Signing out ends push on this browser: the instance forgets the member's subscription for
// it, and the browser drops its own, so whoever signs in next never gets the last member's
// cards. Neither step stops the sign-out when it fails.
export async function forgetThisDevice(
  instance: URL,
  session: ApiSession,
  storage: Storage = localStorage,
  subscription: () => Promise<{ unsubscribe(): Promise<boolean> } | null> = browserSubscription,
) {
  const key = pushStorageKey(companyKey(instance, session));
  const id = storage.getItem(key);
  storage.removeItem(key);
  await Promise.allSettled([
    id &&
      createApiClient({ baseUrl: session.origin, credential: session.credential }).POST(
        "/v1/push-subscriptions/delete",
        { params: { header: { "Gremlet-Organization": session.organizationId } }, body: { id } },
      ),
    subscription().then((held) => held?.unsubscribe()),
  ]);
}

// Why this browser can or cannot get push, before asking it anything.
export type PushSupport = "available" | "insecure" | "iphone" | "unsupported" | "blocked";

export type PushEnvironment = {
  secure: boolean;
  userAgent: string;
  touchPoints: number;
  standalone: boolean;
  serviceWorker: boolean;
  pushManager: boolean;
  permission: NotificationPermission | undefined;
};

export function browserEnvironment(): PushEnvironment {
  return {
    secure: window.isSecureContext,
    userAgent: navigator.userAgent,
    touchPoints: navigator.maxTouchPoints ?? 0,
    standalone:
      window.matchMedia?.("(display-mode: standalone)").matches === true ||
      (navigator as Navigator & { standalone?: boolean }).standalone === true,
    serviceWorker: "serviceWorker" in navigator,
    pushManager: "PushManager" in window,
    permission: "Notification" in window ? Notification.permission : undefined,
  };
}

const appleMobile = (env: PushEnvironment) =>
  /iPhone|iPad|iPod/.test(env.userAgent) ||
  (/Macintosh/.test(env.userAgent) && env.touchPoints > 1);

export function pushSupport(env: PushEnvironment): PushSupport {
  if (!env.secure) return "insecure";
  if (appleMobile(env) && !env.standalone) return "iphone";
  if (!env.serviceWorker || !env.pushManager || env.permission === undefined) return "unsupported";
  if (env.permission === "denied") return "blocked";
  return "available";
}

// The label a new subscription gets: the browser and the system, such as "Chrome on macOS".
export function deviceLabel(userAgent: string) {
  const browser = /Edg\//.test(userAgent)
    ? "Edge"
    : /Firefox\/|FxiOS\//.test(userAgent)
      ? "Firefox"
      : /Chrome\/|CriOS\//.test(userAgent)
        ? "Chrome"
        : /Safari\//.test(userAgent)
          ? "Safari"
          : undefined;
  const system = /iPhone/.test(userAgent)
    ? "iPhone"
    : /iPad/.test(userAgent)
      ? "iPad"
      : /Android/.test(userAgent)
        ? "Android"
        : /Mac OS X|Macintosh/.test(userAgent)
          ? "macOS"
          : /Windows/.test(userAgent)
            ? "Windows"
            : /Linux/.test(userAgent)
              ? "Linux"
              : undefined;
  return [browser, system].filter(Boolean).join(" on ") || "This browser";
}

// The VAPID public key, base64url without padding, as the bytes subscribe takes.
export function keyBytes(key: string) {
  const base64 = key
    .replace(/-/g, "+")
    .replace(/_/g, "/")
    .padEnd(Math.ceil(key.length / 4) * 4, "=");
  return Uint8Array.from(atob(base64), (char) => char.charCodeAt(0));
}

export type PushState =
  | { state: "checking" }
  | { state: "off" }
  | { state: "asking" }
  | { state: "on"; since: string; device: string | null }
  | { state: "failed"; reason?: string }
  | { state: "ended" }
  | { state: Exclude<PushSupport, "available"> };

async function registration() {
  return Promise.race([
    navigator.serviceWorker.ready,
    new Promise<undefined>((resolve) => setTimeout(() => resolve(undefined), 10_000)),
  ]);
}

// Push on this browser: its state against the member's subscriptions, and turning it on
// and off. The subscription this browser holds is remembered by its id, per member.
export function useThisDevice() {
  const company = useCompany();
  const subscriptions = usePushSubscriptions();
  const storageKey = pushStorageKey(company.scope);
  const [thisId, setThisId] = useState(() => localStorage.getItem(storageKey));
  const [busy, setBusy] = useState<PushState | null>(null);
  const support = pushSupport(browserEnvironment());
  const remember = useCallback(
    (id: string | null) => {
      if (id) localStorage.setItem(storageKey, id);
      else localStorage.removeItem(storageKey);
      setThisId(id);
    },
    [storageKey],
  );
  const browser = useQuery({
    queryKey: company.key("push-subscriptions", "this-browser", thisId),
    enabled: support === "available",
    retry: false,
    queryFn: async () => Boolean(await (await registration())?.pushManager.getSubscription()),
  });
  const items = subscriptions.query.data;
  const row = items?.find((item) => item.id === thisId);

  let state: PushState;
  if (busy) state = busy;
  else if (support !== "available") state = { state: support };
  else if (!thisId) state = { state: "off" };
  else if (!items || browser.isPending) state = { state: "checking" };
  else if (row && browser.data)
    state = { state: "on", since: row.created_at, device: row.device ?? null };
  else state = { state: "ended" };

  async function turnOn(device: string) {
    setBusy({ state: "asking" });
    let stage: "browser" | "instance" = "browser";
    try {
      const permission = await Notification.requestPermission();
      if (permission !== "granted") {
        setBusy(null);
        return state;
      }
      setBusy({ state: "checking" });
      const worker = await registration();
      if (!worker) throw new Error();
      const key = await subscriptions.publicKey();
      const existing = await worker.pushManager.getSubscription();
      await existing?.unsubscribe();
      const subscription = await worker.pushManager.subscribe({
        userVisibleOnly: true,
        applicationServerKey: keyBytes(key),
      });
      const { endpoint, keys } = subscription.toJSON();
      if (!endpoint || !keys?.p256dh || !keys.auth) throw new Error();
      stage = "instance";
      const created = await subscriptions.register(
        { endpoint, keys: { p256dh: keys.p256dh, auth: keys.auth } },
        device.trim(),
      );
      remember(created.id);
      await browser.refetch();
      setBusy(null);
    } catch (error) {
      setBusy({
        state: "failed",
        reason:
          stage === "instance" && error instanceof Error && error.message
            ? error.message
            : undefined,
      });
    }
  }

  async function turnOff() {
    const worker = support === "available" ? await registration() : undefined;
    await (await worker?.pushManager.getSubscription())?.unsubscribe();
    if (thisId && row) await subscriptions.remove(thisId);
    remember(null);
    setBusy(null);
  }

  return {
    state,
    thisId,
    subscriptions: subscriptions.query,
    remove: async (id: string) => {
      if (id === thisId) await turnOff();
      else await subscriptions.remove(id);
    },
    turnOn,
    turnOff,
    reset: () => setBusy(null),
  };
}
