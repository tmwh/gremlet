import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { getInstanceUrl, syncDesktopInstanceUrl } from "../instance-config";
import { desktop } from "./api";

const values = new Map<string, string>();
const invoke = vi.fn();

beforeEach(() => {
  values.clear();
  invoke.mockReset();
  vi.stubGlobal("isTauri", true);
  vi.stubGlobal("window", {
    location: { origin: "tauri://localhost" },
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

test("the saved instance is mirrored from the Rust side at start", async () => {
  invoke.mockResolvedValueOnce("https://gremlet.example");
  await syncDesktopInstanceUrl();
  expect(invoke.mock.calls[0]?.[0]).toBe("get_instance_url");
  expect(getInstanceUrl()?.origin).toBe("https://gremlet.example");

  invoke.mockResolvedValueOnce(null);
  await syncDesktopInstanceUrl();
  expect(getInstanceUrl()).toBeNull();
});

test("a failing or garbled answer leaves no instance configured", async () => {
  invoke.mockRejectedValueOnce("broken");
  await syncDesktopInstanceUrl();
  expect(getInstanceUrl()).toBeNull();
  invoke.mockResolvedValueOnce("not a url");
  await syncDesktopInstanceUrl();
  expect(getInstanceUrl()).toBeNull();
});

test("saving goes through the Rust side and mirrors its normalised answer", async () => {
  invoke.mockResolvedValueOnce("https://gremlet.example");
  await expect(desktop.saveInstanceUrl(" https://gremlet.example/ ")).resolves.toBe(
    "https://gremlet.example",
  );
  expect(invoke.mock.calls[0]).toEqual([
    "set_instance_url",
    { url: " https://gremlet.example/ " },
    undefined,
  ]);
  expect(getInstanceUrl()?.origin).toBe("https://gremlet.example");

  invoke.mockRejectedValueOnce('"x" is not an instance address');
  await expect(desktop.saveInstanceUrl("x")).rejects.toBe('"x" is not an instance address');
  expect(getInstanceUrl()?.origin).toBe("https://gremlet.example");
});
