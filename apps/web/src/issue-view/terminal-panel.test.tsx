// @vitest-environment jsdom
import { setupI18n } from "@lingui/core";
import { I18nProvider } from "@lingui/react";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { type ApiSession, ApiSessionContext } from "../api-session";
import { terminalProtocol, workspaceFrame, workspaceSocketUrl } from "../workers/terminal-stream";
import { sentence, terminalAccess } from "./terminal-access";
import { TerminalPanel } from "./terminal-panel";

const emulator = vi.hoisted(() => ({
  write: vi.fn(),
  reset: vi.fn(),
  dispose: vi.fn(),
  onData: vi.fn<(callback: (input: string) => void) => { dispose(): void }>(() => ({
    dispose() {},
  })),
  onResize: vi.fn<
    (callback: (size: { cols: number; rows: number }) => void) => { dispose(): void }
  >(() => ({ dispose() {} })),
}));

vi.mock("@xterm/xterm", () => ({
  Terminal: class {
    cols = 80;
    rows = 24;
    options = { disableStdin: true };
    open() {}
    focus() {}
    loadAddon() {}
    write = emulator.write;
    reset = emulator.reset;
    dispose = emulator.dispose;
    onData = emulator.onData;
    onResize = emulator.onResize;
  },
}));
vi.mock("@xterm/addon-fit", () => ({
  FitAddon: class {
    fit() {}
  },
}));
vi.mock("@xterm/xterm/css/xterm.css", () => ({}));

const ticket = (id: string, n: number) => ({
  terminal_id: id,
  issue_id: "iss_test",
  worker_id: "wkr_test",
  stream_path: `/terminal/v1/workspace/${id}`,
  ticket: `gst_00000000000000000000000000000001_t${n}`,
  expires_at: "2026-12-01T10:00:00Z",
  idle_seconds: 1800,
  grace_seconds: 60,
});

class Socket {
  static OPEN = 1;
  static all: Socket[] = [];
  protocol = terminalProtocol;
  readyState = Socket.OPEN;
  binaryType = "blob";
  onopen?: () => void;
  onmessage?: (event: { data: unknown }) => void;
  onclose?: () => void;
  close = vi.fn();
  send = vi.fn();
  constructor(
    readonly url: URL,
    readonly protocols: string[],
  ) {
    Socket.all.push(this);
  }
}

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  vi.clearAllMocks();
  Socket.all = [];
});

type Route = (request: Request) => Response | Promise<Response>;

function mount(routes: Record<string, Route>) {
  const session: ApiSession = {
    origin: window.location.origin,
    organizationId: "org_test",
    memberId: "mem_test",
    credential: { kind: "cookie" },
  };
  const calls: string[] = [];
  vi.stubGlobal("fetch", async (request: Request) => {
    const { pathname } = new URL(request.url);
    const name = `${request.method} ${pathname}`;
    calls.push(name);
    const route = routes[name];
    return route ? route(request) : Response.json({ title: "Not found" }, { status: 404 });
  });
  vi.stubGlobal("WebSocket", Socket);
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      disconnect() {}
    },
  );
  render(
    <I18nProvider i18n={setupI18n({ locale: "en", messages: { en: {} } })}>
      <ApiSessionContext.Provider value={session}>
        <TerminalPanel
          issueId="iss_test"
          issueKey="GRM-1"
          workerName="atlas"
          access="responsible"
        />
      </ApiSessionContext.Provider>
    </I18nProvider>,
  );
  return calls;
}

const none = () => Response.json({ items: [] });

test("who sees the terminal: the owner of a personal worker, else the responsible member, owners and admins", () => {
  const base = { memberId: "mem_me", responsibleId: "mem_other" };
  expect(terminalAccess({ ...base, worker: { owner_member_id: "mem_me" } })).toBe("owner");
  expect(
    terminalAccess({ ...base, role: "owner", worker: { owner_member_id: "mem_other" } }),
  ).toBeNull();
  expect(terminalAccess({ ...base, responsibleId: "mem_me", worker: {} })).toBe("responsible");
  expect(terminalAccess({ ...base, role: "admin" })).toBe("admin");
  expect(terminalAccess({ ...base, role: "member", worker: { owner_member_id: null } })).toBeNull();
  expect(sentence("the issue is closed, and so is its workspace")).toBe(
    "The issue is closed, and so is its workspace.",
  );
});

test("the socket goes only to the workspace route of the instance, and server frames are read", () => {
  const terminal = ticket("term_a", 1);
  expect(workspaceSocketUrl("https://instance.example", terminal).href).toBe(
    "wss://instance.example/terminal/v1/workspace/term_a",
  );
  expect(() =>
    workspaceSocketUrl("https://instance.example", {
      ...terminal,
      stream_path: "/terminal/v1/sign-in/term_a",
    }),
  ).toThrow("Invalid workspace terminal.");
  expect(workspaceFrame('{"closed":true,"reason":"idle"}')).toEqual({
    kind: "closed",
    reason: "idle",
  });
  expect(workspaceFrame('{"detached":true,"error":"attached elsewhere"}')).toEqual({
    kind: "detached",
  });
  expect(workspaceFrame("not json")).toBeNull();
});

test("opens a terminal, resizes it, carries bytes both ways, and says why it ended", async () => {
  mount({
    "GET /v1/workspace-terminals": none,
    "POST /v1/workspace-terminals": () => Response.json(ticket("term_a", 1), { status: 201 }),
  });
  fireEvent.click(await screen.findByRole("button", { name: "Open a terminal" }));
  await waitFor(() => expect(Socket.all).toHaveLength(1));
  const socket = Socket.all[0];
  expect(socket?.protocols).toEqual([terminalProtocol, ticket("term_a", 1).ticket]);
  expect(socket?.url.href).not.toContain("gst_");
  const output = Uint8Array.from([65, 66]);
  act(() => {
    socket?.onopen?.();
    emulator.onData.mock.calls[0]?.[0]("ls\r");
    socket?.onmessage?.({ data: output.buffer });
  });
  expect(socket?.send.mock.calls[0]).toEqual([JSON.stringify({ cols: 80, rows: 24 })]);
  expect(Array.from(socket?.send.mock.calls[1]?.[0] ?? [])).toEqual([108, 115, 13]);
  expect(emulator.write).toHaveBeenCalledWith(output);
  expect(screen.getByText(/without input/).textContent).toContain("30 minutes");
  act(() => socket?.onmessage?.({ data: '{"closed":true,"reason":"idle"}' }));
  expect(
    screen.getByText(
      "Nothing was typed for 30 minutes, so it ended by itself. The workspace is as you left it.",
    ),
  ).toBeTruthy();
  expect(screen.getByRole("button", { name: "Open again" })).toBeTruthy();
});

test("a dropped connection reattaches to the same shell with a new ticket", async () => {
  const calls = mount({
    "GET /v1/workspace-terminals": none,
    "POST /v1/workspace-terminals": () => Response.json(ticket("term_a", 1), { status: 201 }),
    "POST /v1/workspace-terminals/term_a/attach": () => Response.json(ticket("term_a", 2)),
  });
  fireEvent.click(await screen.findByRole("button", { name: "Open a terminal" }));
  await waitFor(() => expect(Socket.all).toHaveLength(1));
  act(() => {
    Socket.all[0]?.onopen?.();
    Socket.all[0]?.onclose?.();
  });
  await waitFor(() => expect(Socket.all).toHaveLength(2));
  expect(Socket.all[1]?.protocols[1]).toBe(ticket("term_a", 2).ticket);
  expect(calls).toContain("POST /v1/workspace-terminals/term_a/attach");
  act(() => Socket.all[1]?.onopen?.());
  expect(screen.getByRole("button", { name: "Close" })).toBeTruthy();
});

test("after a reload it finds the terminal still open and attaches; another tab can take it and give it back", async () => {
  mount({
    "GET /v1/workspace-terminals": () =>
      Response.json({ items: [{ ...ticket("term_b", 0), created_at: "2026-12-01T10:00:00Z" }] }),
    "POST /v1/workspace-terminals/term_b/attach": () => Response.json(ticket("term_b", 3)),
  });
  await waitFor(() => expect(Socket.all).toHaveLength(1));
  act(() => {
    Socket.all[0]?.onopen?.();
    Socket.all[0]?.onmessage?.({ data: '{"detached":true,"error":"attached elsewhere"}' });
  });
  expect(screen.getByText("This terminal is open in another tab or window now.")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Use it here" }));
  await waitFor(() => expect(Socket.all).toHaveLength(2));
});

test("a refusal shows the platform's reason and offers to try again", async () => {
  mount({
    "GET /v1/workspace-terminals": none,
    "POST /v1/workspace-terminals": () =>
      Response.json(
        {
          title: "Conflict",
          status: 409,
          code: "conflict",
          detail: "you have 3 open terminals, the most one person may have; close one first",
        },
        { status: 409 },
      ),
  });
  fireEvent.click(await screen.findByRole("button", { name: "Open a terminal" }));
  expect((await screen.findByRole("alert")).textContent).toBe(
    "You have 3 open terminals, the most one person may have; close one first.",
  );
  expect(screen.getByRole("button", { name: "Try again" })).toBeTruthy();
  expect(Socket.all).toHaveLength(0);
});
