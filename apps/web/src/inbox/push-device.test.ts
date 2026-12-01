import { afterEach, expect, test, vi } from "vitest";
import type { ApiSession } from "../api-session";
import { companyKey } from "../company/scope";
import {
  deviceLabel,
  forgetThisDevice,
  keyBytes,
  type PushEnvironment,
  pushStorageKey,
  pushSupport,
} from "./push-device";

afterEach(() => vi.unstubAllGlobals());

const chrome =
  "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36";
const iphone =
  "Mozilla/5.0 (iPhone; CPU iPhone OS 18_1 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.1 Mobile/15E148 Safari/604.1";
const ready: PushEnvironment = {
  secure: true,
  userAgent: chrome,
  touchPoints: 0,
  standalone: false,
  serviceWorker: true,
  pushManager: true,
  permission: "default",
};

test("each reason push cannot work here has its own state", () => {
  expect(pushSupport(ready)).toBe("available");
  expect(pushSupport({ ...ready, secure: false })).toBe("insecure");
  expect(pushSupport({ ...ready, permission: "denied" })).toBe("blocked");
  expect(pushSupport({ ...ready, pushManager: false })).toBe("unsupported");
  expect(pushSupport({ ...ready, serviceWorker: false })).toBe("unsupported");
  expect(pushSupport({ ...ready, permission: undefined })).toBe("unsupported");
  expect(pushSupport({ ...ready, userAgent: iphone, pushManager: false })).toBe("iphone");
  expect(pushSupport({ ...ready, userAgent: iphone, standalone: true })).toBe("available");
  expect(pushSupport({ ...ready, secure: false, userAgent: iphone })).toBe("insecure");
});

test("a new device is named for its browser and system", () => {
  expect(deviceLabel(chrome)).toBe("Chrome on macOS");
  expect(deviceLabel(iphone)).toBe("Safari on iPhone");
  expect(
    deviceLabel("Mozilla/5.0 (X11; Linux x86_64; rv:133.0) Gecko/20100101 Firefox/133.0"),
  ).toBe("Firefox on Linux");
  expect(deviceLabel("curl/8")).toBe("This browser");
});

test("the public key is decoded from base64url without padding", () => {
  expect([...keyBytes("AQID_-8")]).toEqual([1, 2, 3, 255, 239]);
});

const instance = new URL("https://gremlet.example");
const session: ApiSession = {
  origin: instance.origin,
  organizationId: "org_00000000000000000000000000000001",
  memberId: "mem_00000000000000000000000000000001",
  credential: { kind: "cookie" },
};

function memoryStorage(entries: Record<string, string>) {
  const map = new Map(Object.entries(entries));
  return {
    getItem: (key: string) => map.get(key) ?? null,
    removeItem: (key: string) => void map.delete(key),
    map,
  } as unknown as Storage & { map: Map<string, string> };
}

test("signing out deletes the member's subscription for this browser and drops the browser's own", async () => {
  const key = pushStorageKey(companyKey(instance, session));
  const other = pushStorageKey(companyKey(instance, { ...session, memberId: "mem_other" }));
  const storage = memoryStorage({ [key]: "psub_1", [other]: "psub_2" });
  const fetch = vi.fn(async (_request: Request) => new Response("{}", { status: 200 }));
  vi.stubGlobal("fetch", fetch);
  const unsubscribe = vi.fn(async () => true);
  await forgetThisDevice(instance, session, storage, async () => ({ unsubscribe }));
  expect(fetch).toHaveBeenCalledTimes(1);
  const request = fetch.mock.calls[0]?.[0] as Request;
  expect(request.method).toBe("POST");
  expect(new URL(request.url).pathname).toBe("/v1/push-subscriptions/delete");
  expect(request.headers.get("Gremlet-Organization")).toBe(session.organizationId);
  expect(await request.json()).toEqual({ id: "psub_1" });
  expect(unsubscribe).toHaveBeenCalledTimes(1);
  expect(storage.map.has(key)).toBe(false);
  expect(storage.map.get(other)).toBe("psub_2");
});

test("a failed delete or no subscription never stops the sign-out", async () => {
  const key = pushStorageKey(companyKey(instance, session));
  const storage = memoryStorage({ [key]: "psub_1" });
  vi.stubGlobal(
    "fetch",
    vi.fn(async () => {
      throw new TypeError("offline");
    }),
  );
  await expect(
    forgetThisDevice(instance, session, storage, async () => {
      throw new Error("no worker");
    }),
  ).resolves.toBeUndefined();
  expect(storage.map.has(key)).toBe(false);

  const fetch = vi.fn();
  vi.stubGlobal("fetch", fetch);
  await forgetThisDevice(instance, session, memoryStorage({}), async () => null);
  expect(fetch).not.toHaveBeenCalled();
});
