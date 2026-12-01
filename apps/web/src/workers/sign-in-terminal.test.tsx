// @vitest-environment jsdom
import { setupI18n } from "@lingui/core";
import { I18nProvider } from "@lingui/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, cleanup, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { type ApiSession, ApiSessionContext } from "../api-session";
import { companyKey } from "../company/scope";
import { SignInTerminal } from "./sign-in-terminal";
import { signInSocketUrl, terminalProtocol } from "./terminal-stream";

const emulator = vi.hoisted(() => ({
  write: vi.fn(),
  dispose: vi.fn(),
  onData: vi.fn<(callback: (input: string) => void) => void>(),
  onResize: vi.fn<(callback: (size: { cols: number; rows: number }) => void) => void>(),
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

const ticket = {
  terminal_id: "term_test",
  stream_path: "/terminal/v1/sign-in/term_test",
  ticket: "gst_00000000000000000000000000000001_fixture",
  expires_at: "2026-12-01T10:00:00Z",
};

class Socket {
  static OPEN = 1;
  static last: Socket | undefined;
  protocol = terminalProtocol;
  readyState = Socket.OPEN;
  onopen?: () => void;
  onmessage?: (event: { data: unknown }) => void;
  close = vi.fn();
  send = vi.fn();
  constructor(
    readonly url: URL,
    readonly protocols: string[],
  ) {
    Socket.last = this;
  }
}

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  vi.clearAllMocks();
  Socket.last = undefined;
});

function mount() {
  const session: ApiSession = {
    origin: window.location.origin,
    organizationId: "org_test",
    memberId: "mem_test",
    credential: { kind: "cookie" },
  };
  const cache = new QueryClient();
  const invalidate = vi.spyOn(cache, "invalidateQueries");
  const fetcher = vi.fn(async () => Response.json(ticket, { status: 201 }));
  vi.stubGlobal("fetch", fetcher);
  vi.stubGlobal("WebSocket", Socket);
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      disconnect() {}
    },
  );
  const i18n = setupI18n({ locale: "en", messages: { en: {} } });
  const view = render(
    <I18nProvider i18n={i18n}>
      <QueryClientProvider client={cache}>
        <ApiSessionContext.Provider value={session}>
          <SignInTerminal workerId="wrk_test" harness="claude_code" />
        </ApiSessionContext.Provider>
      </QueryClientProvider>
    </I18nProvider>,
  );
  return { session, fetcher, invalidate, view, cache };
}

test("tickets are offered only as subprotocols on the configured instance's terminal route", () => {
  expect(signInSocketUrl("https://instance.example", ticket).href).toBe(
    "wss://instance.example/terminal/v1/sign-in/term_test",
  );
  expect(() =>
    signInSocketUrl("https://instance.example", { ...ticket, stream_path: "//other.example" }),
  ).toThrow("Invalid sign-in terminal.");
  expect(() =>
    signInSocketUrl("https://instance.example", {
      ...ticket,
      stream_path: `${ticket.stream_path}?ticket=x`,
    }),
  ).toThrow("Invalid sign-in terminal.");
});

test("forwards resize and keyboard frames, renders binary output, and refetches after exit", async () => {
  const { session, fetcher, invalidate, cache } = mount();
  await waitFor(() => expect(Socket.last).toBeDefined());
  const socket = Socket.last;
  expect(fetcher).toHaveBeenCalledOnce();
  expect(socket?.protocols).toEqual([terminalProtocol, ticket.ticket]);
  expect(socket?.url.href).not.toContain(ticket.ticket);
  const output = Uint8Array.from([65, 66]);
  act(() => {
    socket?.onopen?.();
    emulator.onResize.mock.calls[0]?.[0]({ cols: 71, rows: 20 });
    emulator.onData.mock.calls[0]?.[0]("x\r");
    socket?.onmessage?.({ data: output.buffer });
    socket?.onmessage?.({ data: '{"closed":true,"exit_code":9}' });
  });
  expect(socket?.send.mock.calls.slice(0, 2)).toEqual([
    [JSON.stringify({ cols: 80, rows: 24 })],
    [JSON.stringify({ cols: 71, rows: 20 })],
  ]);
  const keyboard = socket?.send.mock.calls[2]?.[0];
  expect(ArrayBuffer.isView(keyboard)).toBe(true);
  expect(Array.from(keyboard ?? [])).toEqual([120, 13]);
  expect(emulator.write).toHaveBeenCalledWith(output);
  expect(screen.getByRole("alert").textContent).toContain("exited with code 9");
  expect(invalidate).toHaveBeenCalledWith({
    queryKey: [...companyKey(new URL(session.origin), session), "worker-logins", "wrk_test"],
  });
  expect(cache.getMutationCache().getAll()).toEqual([]);
  expect(cache.getQueriesData({})).toEqual([]);
});

test("closing the dialog disposes the terminal and closes the active socket", async () => {
  const { view } = mount();
  await waitFor(() => expect(Socket.last).toBeDefined());
  const socket = Socket.last;
  view.unmount();
  expect(socket?.close).toHaveBeenCalledOnce();
  expect(emulator.dispose).toHaveBeenCalledOnce();
  socket?.onmessage?.({ data: Uint8Array.from([67]).buffer });
  expect(emulator.write).not.toHaveBeenCalled();
});
