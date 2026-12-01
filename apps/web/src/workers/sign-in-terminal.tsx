import { type components, createApiClient } from "@gremlet/api-client";
import { Button } from "@gremlet/ui/components/button";
import { Trans, useLingui } from "@lingui/react/macro";
import { useQueryClient } from "@tanstack/react-query";
import { useContext, useEffect, useRef, useState } from "react";
import { ApiSessionContext } from "../api-session";
import { companyKey } from "../company/scope";
import { getInstanceUrl } from "../instance-config";
import { signInExit, signInSocketUrl, terminalProtocol } from "./terminal-stream";

type Harness = components["schemas"]["Harness"];
type State = { kind: "opening" | "connected" | "error" } | { kind: "exited"; code: number };

export function SignInTerminal({
  accountId,
  workerId,
  harness,
  provider,
}: {
  accountId: string;
  workerId: string;
  harness?: Harness;
  provider?: string;
}) {
  const { t } = useLingui();
  const session = useContext(ApiSessionContext);
  const cache = useQueryClient();
  const host = useRef<HTMLDivElement>(null);
  const [attempt, setAttempt] = useState(0);
  const [state, setState] = useState<State>({ kind: "opening" });
  const command =
    harness === "claude_code"
      ? "claude auth login"
      : harness === "codex"
        ? "codex login --device-auth"
        : harness === "oh_my_pi" && provider === "anthropic"
          ? "omp login anthropic"
          : harness === "oh_my_pi" && provider === "openai"
            ? "omp login openai-codex"
            : null;

  useEffect(() => {
    if (attempt > 0) setState({ kind: "opening" });
    const instance = getInstanceUrl();
    const element = host.current;
    if (!session || instance?.origin !== session.origin || !element) {
      setState({ kind: "error" });
      return;
    }
    const abort = new AbortController();
    const { signal } = abort;
    const refreshAccounts = () =>
      void cache.invalidateQueries({ queryKey: [...companyKey(instance, session), "accounts"] });
    let socket: WebSocket | undefined;
    let disposeTerminal: (() => void) | undefined;

    async function open() {
      if (!element || !session) return;
      try {
        const [{ Terminal }, { FitAddon }] = await Promise.all([
          import("@xterm/xterm"),
          import("@xterm/addon-fit"),
          import("@xterm/xterm/css/xterm.css"),
        ]);
        if (signal.aborted) return;
        const terminal = new Terminal({
          scrollback: 0,
          fontSize: 14,
          fontFamily: "ui-monospace, monospace",
          logLevel: "off",
          disableStdin: true,
          screenReaderMode: true,
          theme: { background: "#13171d", foreground: "#eef2f7", cursor: "#eef2f7" },
          linkHandler: { activate() {} },
        });
        disposeTerminal = () => terminal.dispose();
        terminal.open(element);
        const fit = new FitAddon();
        terminal.loadAddon(fit);
        const fitNow = () => {
          if (element.clientWidth > 0 && element.clientHeight > 0) fit.fit();
        };
        fitNow();
        const observer = new ResizeObserver(fitNow);
        observer.observe(element);
        disposeTerminal = () => {
          observer.disconnect();
          terminal.dispose();
        };

        const client = createApiClient({ baseUrl: session.origin, credential: session.credential });
        const { data, response } = await client.POST("/v1/accounts/sign-in", {
          params: { header: { "Gremlet-Organization": session.organizationId } },
          body: { account_id: accountId, worker_id: workerId },
          cache: "no-store",
          signal,
        });
        if (signal.aborted) return;
        if (!response.ok || !data) throw new Error("Could not open the sign-in terminal.");
        const channel = new WebSocket(signInSocketUrl(session.origin, data), [
          terminalProtocol,
          data.ticket,
        ]);
        socket = channel;
        channel.binaryType = "arraybuffer";
        let ended = false;
        const encoder = new TextEncoder();
        const resize = ({ cols, rows }: { cols: number; rows: number }) => {
          if (channel.readyState === WebSocket.OPEN && !ended) {
            channel.send(JSON.stringify({ cols, rows }));
          }
        };
        terminal.onResize(resize);
        terminal.onData((input) => {
          if (channel.readyState === WebSocket.OPEN && !ended) {
            channel.send(encoder.encode(input));
          }
        });
        channel.onopen = () => {
          if (signal.aborted) return;
          if (channel.protocol !== terminalProtocol) {
            channel.close();
            return;
          }
          resize(terminal);
          terminal.options.disableStdin = false;
          setState({ kind: "connected" });
          terminal.focus();
        };
        channel.onmessage = ({ data }) => {
          if (signal.aborted || ended) return;
          if (data instanceof ArrayBuffer) {
            terminal.write(new Uint8Array(data));
          } else if (typeof data === "string") {
            ended = true;
            terminal.options.disableStdin = true;
            const code = signInExit(data);
            setState(code === null ? { kind: "error" } : { kind: "exited", code });
            channel.close();
            refreshAccounts();
            if (code === 0) window.setTimeout(refreshAccounts, 600);
          }
        };
        channel.onclose = () => {
          if (signal.aborted || ended) return;
          ended = true;
          terminal.options.disableStdin = true;
          setState({ kind: "error" });
          refreshAccounts();
        };
      } catch {
        if (!signal.aborted) setState({ kind: "error" });
      }
    }

    void open();
    return () => {
      abort.abort();
      socket?.close();
      disposeTerminal?.();
      element.replaceChildren();
    };
  }, [accountId, workerId, attempt, session, cache]);

  const failed = state.kind === "error" || (state.kind === "exited" && state.code !== 0);
  return (
    <section aria-label={t`Sign-in terminal`} className="min-w-0 space-y-3">
      <p className="text-sm text-muted-foreground">
        {command ? (
          <Trans>
            This terminal runs only <code className="wrap-anywhere">{command}</code> on the selected
            worker.
          </Trans>
        ) : (
          <Trans>
            This terminal runs only the harness’s sign-in command on the selected worker.
          </Trans>
        )}{" "}
        <Trans>Input is not recorded. Closing the dialog ends the command.</Trans>
      </p>
      <div
        ref={host}
        className="h-64 min-w-0 overflow-hidden rounded-md p-2"
        style={{ backgroundColor: "#13171d" }}
      />
      <p role={failed ? "alert" : "status"} className="text-sm text-muted-foreground">
        {state.kind === "opening"
          ? t`Opening the sign-in terminal…`
          : state.kind === "connected"
            ? t`Connected to the worker.`
            : state.kind === "exited"
              ? t`Sign-in command exited with code ${state.code}.`
              : t`The sign-in terminal did not complete. Check that the worker is online and try again.`}
      </p>
      {failed && (
        <Button variant="outline" size="sm" onClick={() => setAttempt((previous) => previous + 1)}>
          <Trans>Try again</Trans>
        </Button>
      )}
    </section>
  );
}
