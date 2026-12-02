import { expect, test } from "vitest";
import { loginPays, type WorkerLogin, workersOnKey } from "./login-queries";

const login = (worker_id: string, extra: Partial<WorkerLogin> = {}) =>
  ({
    worker_id,
    harness: "codex",
    state: "signed_in",
    acknowledged: true,
    blocked: null,
    limits: [],
    official_client: true,
    ...extra,
  }) as WorkerLogin;
const worker = (id: string, hostname: string, harnesses = ["codex"], revoked_at?: string) =>
  ({
    id,
    name: hostname,
    hostname,
    revoked_at,
    harnesses: harnesses.map((harness) => ({ harness, versions: [] })),
  }) as never;

test("a worker runs a harness on the organization's key unless a login of its own pays", () => {
  const workers = [
    worker("w1", "atlas"),
    worker("w2", "mira-mbp"),
    worker("w3", "expired-box"),
    worker("w4", "forbidden-box"),
    worker("w5", "unread-box"),
    worker("w6", "claude-only", ["claude_code"]),
    worker("w7", "gone", ["codex"], "2026-12-01T00:00:00Z"),
  ];
  const logins = [
    login("w2"),
    login("w3", { state: "expired" }),
    login("w4", { blocked: "unofficial_client_forbidden" }),
    login("w5", { acknowledged: false }),
  ];
  expect(workersOnKey("codex", workers, logins)).toEqual([
    "atlas",
    "expired-box",
    "forbidden-box",
    "unread-box",
  ]);
  expect(loginPays(login("w2", { limited_until: "2999-01-01T00:00:00Z" }))).toBe(true);
  expect(loginPays(undefined)).toBe(false);
});

test("oh-my-pi on a container worker runs on the organization's keys even with a login that pays", () => {
  const box = {
    ...(worker("w1", "atlas", ["oh_my_pi"]) as object),
    container_runtime: true,
  } as never;
  const laptop = worker("w2", "mira-mbp", ["oh_my_pi"]);
  const logins = [login("w1", { harness: "oh_my_pi" }), login("w2", { harness: "oh_my_pi" })];
  expect(workersOnKey("oh_my_pi", [box, laptop], logins)).toEqual(["atlas"]);
  expect(workersOnKey("codex", [box], [login("w1")])).toEqual([]);
});
