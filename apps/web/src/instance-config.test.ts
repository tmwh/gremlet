import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { hostBridge } from "./host-bridge";
import { getInstanceUrl, setDesktopInstanceUrl } from "./instance-config";

const values = new Map<string, string>();
const invoke = vi.fn(async () => "native-result");

beforeEach(() => {
  values.clear();
  invoke.mockClear();
  vi.stubGlobal("isTauri", false);
  vi.stubGlobal("window", {
    location: { origin: "https://gremlet.example" },
    localStorage: {
      getItem: (key: string) => values.get(key) ?? null,
      setItem: (key: string, value: string) => values.set(key, value),
      removeItem: (key: string) => values.delete(key),
    },
    __TAURI_INTERNALS__: { invoke },
  });
});

afterEach(() => {
  vi.unstubAllGlobals();
});

test("a browser uses its origin and ignores desktop configuration and calls", async () => {
  expect(hostBridge.isDesktop()).toBe(false);
  setDesktopInstanceUrl("https://another.example");
  expect(getInstanceUrl()?.origin).toBe("https://gremlet.example");
  expect(values.size).toBe(0);
  await expect(hostBridge.invoke("example")).resolves.toBeUndefined();
  expect(invoke).not.toHaveBeenCalled();
});

test("desktop uses the saved instance instead of the asset origin", () => {
  vi.stubGlobal("isTauri", true);
  expect(getInstanceUrl()).toBeNull();
  setDesktopInstanceUrl("http://dev.example:8080/");
  expect(getInstanceUrl()?.origin).toBe("http://dev.example:8080");
  setDesktopInstanceUrl(null);
  expect(getInstanceUrl()).toBeNull();
});

test("desktop rejects unusable and credential-bearing URLs without overwriting the selection", () => {
  vi.stubGlobal("isTauri", true);
  setDesktopInstanceUrl("https://gremlet.example");
  for (const url of [
    "tauri://localhost",
    "https://user:password@example.test",
    "https://example.test/path",
    "https://example.test?q=1",
    "https://example.test/#fragment",
    "relative",
  ]) {
    expect(() => setDesktopInstanceUrl(url)).toThrow(TypeError);
  }
  expect(getInstanceUrl()?.origin).toBe("https://gremlet.example");
  for (const key of values.keys()) values.set(key, "invalid-value");
  expect(getInstanceUrl()).toBeNull();
});

test("only the desktop bridge forwards a native call", async () => {
  vi.stubGlobal("isTauri", true);
  const args = { example: "data" };
  await expect(hostBridge.invoke<string>("example", args)).resolves.toBe("native-result");
  expect(invoke).toHaveBeenCalledWith("example", args, undefined);
});
