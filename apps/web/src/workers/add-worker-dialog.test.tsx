// @vitest-environment jsdom
import { setupI18n } from "@lingui/core";
import { I18nProvider } from "@lingui/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { type ApiSession, ApiSessionContext } from "../api-session";
import { AddWorkerDialog, WORKER_ENROLLMENT_LABEL } from "./add-worker-dialog";

const canary = "synthetic-enrollment-test-value";

function setup(role: ApiSession["role"] = "admin", expiresInMs = 600_000, refusePairing = false) {
  const cache = new QueryClient();
  const copy = vi.fn(async (_text: string) => {});
  Object.defineProperty(navigator, "clipboard", {
    configurable: true,
    value: { writeText: copy },
  });
  const create = vi.fn();
  const revoke = vi.fn();
  const list = vi.fn();
  const pairings = vi.fn();
  const lookups = vi.fn();
  const removals = vi.fn();
  const workers = vi.fn(() => [{ hostname: "unrelated-worker", labels: {}, status: "online" }]);
  const token = {
    id: "enr_test",
    expires_at: new Date(Date.now() + expiresInMs).toISOString(),
    max_uses: 1,
    uses: 0,
    revoked_at: null,
  };
  const fetcher = vi.fn(async (request: Request) => {
    expect(request.headers.get("Gremlet-Organization")).toBe("org_test");
    const path = new URL(request.url).pathname;
    if (path === "/v1/workers") return Response.json({ items: workers() });
    if (path === "/v1/worker-pairings/lookup") {
      lookups(await request.json());
      return refusePairing
        ? Response.json(
            {
              title: "Not found",
              status: 404,
              code: "not_found",
              detail: "the pairing code is unknown, used or expired",
            },
            { status: 404 },
          )
        : Response.json({
            hostname: "otter-mac",
            os: "macos",
            arch: "aarch64",
            key_fingerprint: "SHA256:fixture-fingerprint",
            expires_at: new Date(Date.now() + 600_000).toISOString(),
          });
    }
    if (path === "/v1/worker-pairings/confirm") {
      const body = await request.json();
      pairings(body);
      return refusePairing
        ? Response.json(
            {
              title: "Not found",
              status: 404,
              code: "not_found",
              detail: "the pairing code is unknown, used or expired",
            },
            { status: 404 },
          )
        : Response.json(
            {
              id: "wkr_paired",
              name: body.name ?? "otter-mac",
              hostname: "otter-mac",
              key_fingerprint: "SHA256:fixture-fingerprint",
              owner_member_id: "mem_test",
              status: "offline",
              labels: {},
            },
            { status: 201 },
          );
    }
    if (path === "/v1/workers/remove") {
      removals(await request.json());
      return Response.json({ id: "wkr_paired" });
    }
    if (path === "/v1/enrollment-tokens/revoke") {
      revoke(await request.json());
      return Response.json({ ...token, revoked_at: new Date().toISOString() });
    }
    if (path === "/v1/enrollment-tokens" && request.method === "POST") {
      create(await request.json(), request.cache);
      return Response.json({ token: canary, enrollment_token: token }, { status: 201 });
    }
    if (path === "/v1/enrollment-tokens") {
      list();
      return Response.json({ items: [token] });
    }
    throw new Error(`Unexpected request to ${path}`);
  });
  vi.stubGlobal("fetch", fetcher);
  render(
    <I18nProvider i18n={setupI18n({ locale: "en", messages: { en: {} } })}>
      <QueryClientProvider client={cache}>
        <ApiSessionContext.Provider
          value={{
            origin: window.location.origin,
            organizationId: "org_test",
            memberId: "mem_test",
            credential: { kind: "cookie" },
            role,
          }}
        >
          <AddWorkerDialog />
        </ApiSessionContext.Provider>
      </QueryClientProvider>
    </I18nProvider>,
  );
  return {
    cache,
    copy,
    create,
    fetcher,
    list,
    lookups,
    pairings,
    removals,
    revoke,
    token,
    workers,
  };
}

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  Reflect.deleteProperty(navigator, "clipboard");
});

test("US-06.1 provides the token-file command and waits for the matching registered worker", async () => {
  const { cache, copy, create, list, token, workers } = setup();
  fireEvent.click(screen.getByRole("button", { name: "Add worker" }));
  fireEvent.click(screen.getByRole("radio", { name: /A shared Linux server/ }));
  fireEvent.change(screen.getByLabelText("Worker pool (optional)"), {
    target: { value: " servers " },
  });
  fireEvent.click(screen.getByRole("button", { name: "Create enrollment token" }));
  const copyToken = await screen.findByRole("button", { name: "Copy token" });
  const [input, cacheMode] = create.mock.calls[0] ?? [];
  const marker = input.labels[WORKER_ENROLLMENT_LABEL];
  expect(typeof marker).toBe("string");
  expect(input).toMatchObject({ max_uses: 1, expires_in_minutes: 10, pool: "servers" });
  expect(cacheMode).toBe("no-store");
  expect(screen.getByText(/gremlet worker enroll/).textContent).toBe(
    `gremlet worker enroll --server '${window.location.origin}' --token-file ./gremlet-enrollment-token`,
  );
  expect(screen.queryByText("Worker added")).toBeNull();
  expect(document.body.textContent).not.toContain(canary);
  expect(JSON.stringify(cache.getQueriesData({}))).not.toContain(canary);
  expect(cache.getMutationCache().getAll()).toEqual([]);
  expect(copy).not.toHaveBeenCalled();
  fireEvent.click(copyToken);
  expect(await screen.findByText("Token copied.")).toBeTruthy();
  expect(copy).toHaveBeenCalledExactlyOnceWith(canary);
  await waitFor(() => expect(list).toHaveBeenCalled());

  token.uses = 1;
  await screen.findByText("Token used. Waiting for the worker to appear…", {}, { timeout: 4000 });
  expect(screen.queryByRole("button", { name: "Copy token" })).toBeNull();
  workers.mockReturnValue([
    {
      hostname: "registered-worker",
      labels: { [WORKER_ENROLLMENT_LABEL]: marker },
      status: "offline",
    },
  ]);
  expect(await screen.findByText("registered-worker", {}, { timeout: 4000 })).toBeTruthy();
  expect(screen.getByText("Worker added")).toBeTruthy();
  expect(document.body.textContent).not.toContain(marker);
});

test("revokes by id and never restores the previous token when the dialog reopens", async () => {
  const { create, revoke } = setup("owner");
  fireEvent.click(screen.getByRole("button", { name: "Add worker" }));
  fireEvent.click(screen.getByRole("radio", { name: /A shared Linux server/ }));
  fireEvent.click(screen.getByRole("button", { name: "Create enrollment token" }));
  fireEvent.click(await screen.findByRole("button", { name: "Revoke token" }));
  expect(await screen.findByText("The token was revoked.")).toBeTruthy();
  expect(revoke).toHaveBeenCalledExactlyOnceWith({ id: "enr_test" });
  fireEvent.click(screen.getByRole("button", { name: "Close" }));
  fireEvent.click(screen.getByRole("button", { name: "Add worker" }));
  fireEvent.click(screen.getByRole("radio", { name: /A shared Linux server/ }));
  expect(screen.queryByRole("button", { name: "Copy token" })).toBeNull();
  expect(create).toHaveBeenCalledTimes(1);
});

test("offers a browser member only this computer, by pairing, and never a token", () => {
  const { create } = setup("member");
  fireEvent.click(screen.getByRole("button", { name: "Add worker" }));
  expect(screen.queryByRole("radio")).toBeNull();
  expect(screen.getByText(/gremlet worker pair/).textContent).toBe(
    `gremlet worker pair --server '${window.location.origin}'`,
  );
  expect(screen.queryByRole("button", { name: "Create enrollment token" })).toBeNull();
  expect(create).not.toHaveBeenCalled();
});

test("TMW-163 pairs this computer from the browser with the printed code, a name and the setting-up tick, shows its fingerprint, and can remove it", async () => {
  const { lookups, pairings, removals } = setup("admin");
  fireEvent.click(screen.getByRole("button", { name: "Add worker" }));
  expect(screen.getByRole("radio", { name: /This computer/ })).toHaveProperty("checked", true);
  fireEvent.change(screen.getByLabelText("Pairing code"), { target: { value: " k7q4-mxab " } });
  fireEvent.click(screen.getByRole("button", { name: "Look up the computer" }));
  expect(await screen.findByText("Is this your computer?")).toBeTruthy();
  expect(lookups).toHaveBeenCalledExactlyOnceWith({ code: "k7q4-mxab" });
  expect(screen.getByText("otter-mac").closest("p")?.textContent).toBe(
    "The code k7q4-mxab belongs to otter-mac (macos · aarch64).",
  );
  expect(screen.getByText("SHA256:fixture-fingerprint")).toBeTruthy();
  const name = screen.getByLabelText("Worker name");
  expect(name).toHaveProperty("value", "otter-mac");
  const confirm = screen.getByRole("button", { name: "Confirm pairing" });
  expect(confirm).toHaveProperty("disabled", true);
  fireEvent.change(name, { target: { value: "  Otter's laptop " } });
  expect(confirm).toHaveProperty("disabled", true);
  const tick = screen.getByRole("checkbox", { name: "I am setting this computer up right now." });
  fireEvent.click(tick);
  expect(confirm).toHaveProperty("disabled", false);
  fireEvent.change(name, { target: { value: "   " } });
  expect(confirm).toHaveProperty("disabled", true);
  fireEvent.change(name, { target: { value: "  Otter's laptop " } });
  expect(pairings).not.toHaveBeenCalled();
  fireEvent.click(confirm);
  expect(await screen.findByText("Paired as your personal worker")).toBeTruthy();
  expect(pairings).toHaveBeenCalledExactlyOnceWith({ code: "k7q4-mxab", name: "Otter's laptop" });
  expect(screen.getByText("SHA256:fixture-fingerprint")).toBeTruthy();
  expect(document.querySelector("[data-worker-name]")?.textContent).toBe("Otter's laptop");
  expect(document.querySelector("[data-hostname]")?.textContent).toBe("otter-mac");
  fireEvent.click(screen.getByRole("button", { name: "Remove this worker" }));
  expect(await screen.findByText("Otter's laptop was removed. Nothing runs on it.")).toBeTruthy();
  expect(removals).toHaveBeenCalledExactlyOnceWith({ id: "wkr_paired" });
});

test("a refused pairing code shows the platform's reason", async () => {
  setup("member", 600_000, true);
  fireEvent.click(screen.getByRole("button", { name: "Add worker" }));
  fireEvent.change(screen.getByLabelText("Pairing code"), { target: { value: "AAAA-BBBB" } });
  fireEvent.click(screen.getByRole("button", { name: "Look up the computer" }));
  expect((await screen.findByRole("alert")).textContent).toBe(
    "The pairing code is unknown, used or expired.",
  );
});

test("does not offer a token that has already expired", async () => {
  const { copy } = setup("admin", -1000);
  fireEvent.click(screen.getByRole("button", { name: "Add worker" }));
  fireEvent.click(screen.getByRole("radio", { name: /A shared Linux server/ }));
  fireEvent.click(screen.getByRole("button", { name: "Create enrollment token" }));
  expect(await screen.findByText("The token expired.")).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Copy token" })).toBeNull();
  expect(copy).not.toHaveBeenCalled();
});
