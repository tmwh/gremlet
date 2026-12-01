import { type components, createApiClient } from "@gremlet/api-client";
import { Button } from "@gremlet/ui/components/button";
import { Plural, Trans, useLingui } from "@lingui/react/macro";
import { CircleAlert, Clock, SquareTerminal } from "lucide-react";
import { useContext, useEffect, useEffectEvent, useRef, useState } from "react";
import { ApiSessionContext } from "../api-session";
import { getInstanceUrl } from "../instance-config";
import { terminalProtocol, workspaceFrame, workspaceSocketUrl } from "../workers/terminal-stream";
import { sentence, type TerminalAccess } from "./terminal-access";

type Ticket = components["schemas"]["WorkspaceTerminal"];
type Phase =
  | { kind: "idle" | "opening" | "open" | "reconnecting" | "detached" | "error" }
  | { kind: "ended"; reason: string; at: Date }
  | { kind: "refused"; detail: string };
type Screen = {
  terminal: import("@xterm/xterm").Terminal;
  dispose(): void;
};

const retryDelay = 2000;

export function TerminalPanel({
  issueId,
  issueKey,
  workerName,
  access,
  unavailable,
}: {
  issueId: string;
  issueKey: string;
  workerName?: string;
  access: TerminalAccess;
  unavailable?: string;
}) {
  const { i18n, t } = useLingui();
  const session = useContext(ApiSessionContext);
  const host = useRef<HTMLDivElement>(null);
  const screen = useRef<Promise<Screen> | undefined>(undefined);
  const alive = useRef(true);
  const drops = useRef(0);
  const [ticket, setTicket] = useState<Ticket>();
  const [phase, setPhase] = useState<Phase>({ kind: "idle" });
  const worker = workerName ?? t`the worker`;

  function api() {
    if (!session || getInstanceUrl()?.origin !== session.origin) {
      throw new Error("No active company session.");
    }
    return {
      client: createApiClient({ baseUrl: session.origin, credential: session.credential }),
      header: { "Gremlet-Organization": session.organizationId },
    };
  }

  async function attach(terminalId: string) {
    const { client, header } = api();
    const { data, error } = await client.POST("/v1/workspace-terminals/{terminal_id}/attach", {
      params: { header, path: { terminal_id: terminalId } },
      body: {},
      cache: "no-store",
    });
    if (data) return { ticket: data };
    if (error) return { gone: /closed: ([a-z_]+)/.exec(error.detail ?? "")?.[1] ?? "disconnected" };
    throw new Error("Could not reach the instance.");
  }

  const resume = useEffectEvent(async () => {
    const { client, header } = api();
    const { data } = await client.GET("/v1/workspace-terminals", {
      params: { header, query: { issue: issueId } },
      cache: "no-store",
    });
    const open = data?.items.at(-1);
    if (!open || !alive.current) return;
    setPhase({ kind: "reconnecting" });
    const attached = await attach(open.terminal_id);
    if (!alive.current) return;
    if ("ticket" in attached) setTicket(attached.ticket);
    else setPhase({ kind: "idle" });
  });

  const reconnect = useEffectEvent(async (previous: Ticket) => {
    drops.current += 1;
    if (drops.current > 3) {
      setPhase({ kind: "error" });
      return;
    }
    setPhase({ kind: "reconnecting" });
    const deadline = Date.now() + previous.grace_seconds * 1000;
    while (alive.current) {
      try {
        const attached = await attach(previous.terminal_id);
        if (!alive.current) return;
        if ("ticket" in attached) setTicket(attached.ticket);
        else setPhase({ kind: "ended", reason: attached.gone, at: new Date() });
        return;
      } catch {}
      if (Date.now() + retryDelay > deadline) {
        setPhase({ kind: "ended", reason: "disconnected", at: new Date() });
        return;
      }
      await new Promise((resolve) => window.setTimeout(resolve, retryDelay));
    }
  });

  useEffect(() => {
    alive.current = true;
    void resume().catch(() => setPhase({ kind: "idle" }));
    return () => {
      alive.current = false;
      void screen.current?.then((view) => view.dispose());
      screen.current = undefined;
    };
  }, []);

  useEffect(() => {
    const element = host.current;
    if (!ticket || !session || !element) return;
    const abort = new AbortController();
    const { signal } = abort;
    let ended = false;
    let channel: WebSocket | undefined;
    const listeners: { dispose(): void }[] = [];

    screen.current ??= (async () => {
      const [{ Terminal }, { FitAddon }] = await Promise.all([
        import("@xterm/xterm"),
        import("@xterm/addon-fit"),
        import("@xterm/xterm/css/xterm.css"),
      ]);
      const terminal = new Terminal({
        scrollback: 2000,
        fontSize: 13,
        fontFamily: "ui-monospace, monospace",
        logLevel: "off",
        disableStdin: true,
        screenReaderMode: true,
        theme: { background: "#13171d", foreground: "#eef2f7", cursor: "#eef2f7" },
        linkHandler: { activate() {} },
      });
      terminal.open(element);
      const fit = new FitAddon();
      terminal.loadAddon(fit);
      const fitNow = () => {
        if (element.clientWidth > 0 && element.clientHeight > 0) fit.fit();
      };
      fitNow();
      const observer = new ResizeObserver(fitNow);
      observer.observe(element);
      return {
        terminal,
        dispose() {
          observer.disconnect();
          terminal.dispose();
          element.replaceChildren();
        },
      };
    })();

    void screen.current
      .then(({ terminal }) => {
        if (signal.aborted) return;
        const socket = new WebSocket(workspaceSocketUrl(session.origin, ticket), [
          terminalProtocol,
          ticket.ticket,
        ]);
        channel = socket;
        socket.binaryType = "arraybuffer";
        let opened = false;
        const encoder = new TextEncoder();
        const resize = ({ cols, rows }: { cols: number; rows: number }) => {
          if (socket.readyState === WebSocket.OPEN && !ended) {
            socket.send(JSON.stringify({ cols, rows }));
          }
        };
        listeners.push(
          terminal.onResize(resize),
          terminal.onData((input) => {
            if (socket.readyState === WebSocket.OPEN && !ended) socket.send(encoder.encode(input));
          }),
        );
        socket.onopen = () => {
          if (signal.aborted) return;
          if (socket.protocol !== terminalProtocol) {
            socket.close();
            return;
          }
          opened = true;
          drops.current = 0;
          resize(terminal);
          terminal.options.disableStdin = false;
          setPhase({ kind: "open" });
          terminal.focus();
        };
        socket.onmessage = ({ data }) => {
          if (signal.aborted || ended) return;
          if (data instanceof ArrayBuffer) {
            terminal.write(new Uint8Array(data));
            return;
          }
          if (typeof data !== "string") return;
          const message = workspaceFrame(data);
          if (!message) return;
          ended = true;
          terminal.options.disableStdin = true;
          setPhase(
            message.kind === "detached"
              ? { kind: "detached" }
              : { kind: "ended", reason: message.reason, at: new Date() },
          );
        };
        socket.onclose = () => {
          if (signal.aborted || ended) return;
          ended = true;
          terminal.options.disableStdin = true;
          if (!opened) drops.current += 1;
          void reconnect(ticket);
        };
      })
      .catch(() => {
        if (!signal.aborted) setPhase({ kind: "error" });
      });

    return () => {
      abort.abort();
      ended = true;
      channel?.close();
      for (const listener of listeners) listener.dispose();
    };
  }, [ticket, session]);

  async function open() {
    setPhase({ kind: "opening" });
    try {
      const { client, header } = api();
      const { data, error, response } = await client.POST("/v1/workspace-terminals", {
        params: { header },
        body: { issue: issueId },
        cache: "no-store",
      });
      if (data) {
        drops.current = 0;
        void screen.current?.then(({ terminal }) => terminal.reset());
        setTicket(data);
        return;
      }
      if ((response.status === 403 || response.status === 409) && error?.detail) {
        setPhase({ kind: "refused", detail: sentence(error.detail) });
        return;
      }
    } catch {}
    setPhase({ kind: "error" });
  }

  async function takeOver() {
    if (!ticket) return;
    setPhase({ kind: "reconnecting" });
    try {
      const attached = await attach(ticket.terminal_id);
      if ("ticket" in attached) setTicket(attached.ticket);
      else setPhase({ kind: "ended", reason: attached.gone, at: new Date() });
    } catch {
      setPhase({ kind: "error" });
    }
  }

  async function close() {
    if (!ticket) return;
    try {
      const { client, header } = api();
      const { data } = await client.POST("/v1/workspace-terminals/{terminal_id}/close", {
        params: { header, path: { terminal_id: ticket.terminal_id } },
        body: {},
        cache: "no-store",
      });
      setPhase({
        kind: "ended",
        reason: data?.close_reason ?? "closed",
        at: data ? new Date(data.closed_at) : new Date(),
      });
    } catch {
      setPhase({ kind: "error" });
    }
  }

  const minutes = Math.max(1, Math.round((ticket?.idle_seconds ?? 1800) / 60));
  const endedReason = (reason: string) =>
    reason === "closed"
      ? t`You closed this terminal.`
      : reason === "exited"
        ? t`The shell exited.`
        : reason === "idle"
          ? t`Nothing was typed for ${minutes} minutes, so it ended by itself. The workspace is as you left it.`
          : reason === "disconnected"
            ? t`Its connection stayed away too long, so it ended. The workspace is as you left it.`
            : reason === "issue_closed"
              ? t`The issue closed, and its terminal with it.`
              : reason === "workspace_released"
                ? t`The issue’s workspace was released, and its terminal with it.`
                : reason === "worker_gone"
                  ? t`${worker} disconnected, and the terminal with it.`
                  : t`The terminal ended.`;
  const showScreen =
    Boolean(ticket) &&
    (phase.kind === "open" ||
      phase.kind === "reconnecting" ||
      phase.kind === "detached" ||
      phase.kind === "ended");
  const startable = phase.kind === "idle" || phase.kind === "refused" || phase.kind === "error";

  return (
    <section aria-label={t`Terminal`} data-terminal={phase.kind} className="min-w-0 space-y-3">
      <p className="text-sm text-muted-foreground">
        <Trans>
          A shell in this issue’s workspace on {worker}. The team keeps working and does not see
          what you do here. Nothing typed here is recorded.
        </Trans>
      </p>
      {unavailable && startable && (
        <p
          role="status"
          className="flex gap-2 rounded-md border border-border bg-muted/50 p-2 text-sm"
        >
          <CircleAlert aria-hidden className="mt-0.5 size-4 shrink-0" />
          <span>{unavailable}</span>
        </p>
      )}
      {phase.kind === "open" && (
        <div className="flex flex-wrap items-center gap-2 text-xs">
          <span className="font-medium text-status-working">
            <Trans>Open</Trans>
          </span>
          <span className="min-w-0 flex-1 truncate font-mono text-muted-foreground">
            {issueKey} · {worker}
          </span>
          <Button variant="outline" size="sm" onClick={() => void close()}>
            <Trans>Close</Trans>
          </Button>
        </div>
      )}
      <div
        ref={host}
        role="log"
        aria-label={t`Terminal in the workspace of ${issueKey}`}
        className={showScreen ? "h-80 min-w-0 overflow-hidden rounded-md p-2" : "hidden"}
        style={{ backgroundColor: "#13171d" }}
      />
      {phase.kind === "opening" && (
        <p role="status" className="text-sm text-muted-foreground">
          <Trans>Opening a terminal…</Trans>
        </p>
      )}
      {phase.kind === "reconnecting" && (
        <p role="status" className="text-sm text-muted-foreground">
          <Trans>Connecting to the same shell again…</Trans>
        </p>
      )}
      {phase.kind === "detached" && (
        <div className="space-y-2">
          <p role="status" className="text-sm">
            <Trans>This terminal is open in another tab or window now.</Trans>
          </p>
          <Button variant="outline" size="sm" onClick={() => void takeOver()}>
            <Trans>Use it here</Trans>
          </Button>
        </div>
      )}
      {phase.kind === "ended" && (
        <p
          role="status"
          data-close-reason={phase.reason}
          className="flex gap-2 rounded-md border border-border bg-muted/50 p-2 text-sm"
        >
          <Clock aria-hidden className="mt-0.5 size-4 shrink-0" />
          <span>
            <span className="font-medium">
              <Trans>This terminal ended at {i18n.date(phase.at, { timeStyle: "short" })}.</Trans>
            </span>{" "}
            {endedReason(phase.reason)}
          </span>
        </p>
      )}
      {phase.kind === "refused" && (
        <p role="alert" className="text-sm">
          {phase.detail}
        </p>
      )}
      {phase.kind === "error" && (
        <p role="alert" className="text-sm">
          <Trans>Could not open a terminal. Check that the worker is online and try again.</Trans>
        </p>
      )}
      {(startable || phase.kind === "ended") && !unavailable && (
        <Button size="sm" onClick={() => void open()}>
          <SquareTerminal aria-hidden />
          {phase.kind === "ended" ? (
            <Trans>Open again</Trans>
          ) : phase.kind === "idle" ? (
            <Trans>Open a terminal</Trans>
          ) : (
            <Trans>Try again</Trans>
          )}
        </Button>
      )}
      <p className="text-xs text-muted-foreground">
        {phase.kind === "open" ? (
          <Trans>
            It ends when you close it, or by itself after{" "}
            <Plural value={minutes} one="# minute" other="# minutes" /> without input. The audit log
            records who opened and closed it, and when.
          </Trans>
        ) : access === "owner" ? (
          <Trans>
            It opens in the workspace’s directory, as your own user on {worker}. It works during a
            run and between runs.
          </Trans>
        ) : (
          <Trans>
            It opens in the workspace’s directory, in a container without the run’s secrets or any
            harness login. It works during a run and between runs.
          </Trans>
        )}
      </p>
      <p className="border-t border-border pt-3 text-xs text-muted-foreground">
        {access === "owner" ? (
          <Trans>
            You see this tab because {worker} is your own worker. Nobody else can open a terminal on
            it.
          </Trans>
        ) : access === "responsible" ? (
          <Trans>
            You see this tab because you are responsible for this issue. On a shared worker, the
            issue’s responsible member and the organization’s owners and admins see it. Nobody else
            does.
          </Trans>
        ) : (
          <Trans>
            You see this tab because you are an owner or admin of the organization. On a shared
            worker, the issue’s responsible member and the organization’s owners and admins see it.
            Nobody else does.
          </Trans>
        )}
      </p>
    </section>
  );
}
