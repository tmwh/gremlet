import { expect, test } from "vitest";
import { deviceLabel, keyBytes, type PushEnvironment, pushSupport } from "./push-device";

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
