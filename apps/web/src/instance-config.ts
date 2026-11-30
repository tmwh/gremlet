import { hostBridge } from "./host-bridge";

const activeInstanceKey = "gremlet.active-instance";

function parseInstanceUrl(raw: string): URL {
  const url = new URL(raw);
  if (
    (url.protocol !== "http:" && url.protocol !== "https:") ||
    url.username ||
    url.password ||
    url.pathname !== "/" ||
    url.search ||
    url.hash
  ) {
    throw new TypeError("Expected an HTTP(S) instance origin.");
  }
  return url;
}

export function getInstanceUrl(): URL | null {
  if (!hostBridge.isDesktop()) return parseInstanceUrl(window.location.origin);
  try {
    const saved = window.localStorage.getItem(activeInstanceKey);
    return saved === null ? null : parseInstanceUrl(saved);
  } catch {
    return null;
  }
}

export function setDesktopInstanceUrl(url: string | null): void {
  if (!hostBridge.isDesktop()) return;
  if (url === null) {
    window.localStorage.removeItem(activeInstanceKey);
    return;
  }
  window.localStorage.setItem(activeInstanceKey, parseInstanceUrl(url).origin);
}

/** Mirror the instance the Rust side saved into the synchronous accessor above. */
export async function syncDesktopInstanceUrl(): Promise<void> {
  const saved = await hostBridge.invoke<string | null>("get_instance_url").catch(() => null);
  if (saved === undefined) return;
  try {
    setDesktopInstanceUrl(saved);
  } catch {
    setDesktopInstanceUrl(null);
  }
}
