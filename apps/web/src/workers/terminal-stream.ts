import type { components } from "@gremlet/api-client";

export const terminalProtocol = "gremlet-terminal.v1";

type Attachable = Pick<
  components["schemas"]["SignInTerminal"],
  "terminal_id" | "stream_path" | "ticket"
>;

function terminalSocketUrl(origin: string, terminal: Attachable, route: string, name: string) {
  if (
    !/^[-_a-z0-9]+$/i.test(terminal.terminal_id) ||
    terminal.stream_path !== `/terminal/v1/${route}/${terminal.terminal_id}` ||
    !/^gst_[a-f0-9]{32}_[a-z0-9_-]+$/i.test(terminal.ticket)
  ) {
    throw new Error(`Invalid ${name} terminal.`);
  }
  const url = new URL(terminal.stream_path, origin);
  if (url.protocol !== "https:" && url.protocol !== "http:") {
    throw new Error(`Invalid ${name} instance.`);
  }
  url.protocol = url.protocol === "https:" ? "wss:" : "ws:";
  return url;
}

export function signInSocketUrl(origin: string, terminal: Attachable) {
  return terminalSocketUrl(origin, terminal, "sign-in", "sign-in");
}

export function workspaceSocketUrl(origin: string, terminal: Attachable) {
  return terminalSocketUrl(origin, terminal, "workspace", "workspace");
}

function frame(text: string): Record<string, unknown> | null {
  try {
    const message: unknown = JSON.parse(text);
    return message && typeof message === "object" ? (message as Record<string, unknown>) : null;
  } catch {
    return null;
  }
}

export function signInExit(text: string): number | null {
  const message = frame(text);
  return message?.closed === true &&
    typeof message.exit_code === "number" &&
    Number.isSafeInteger(message.exit_code)
    ? message.exit_code
    : null;
}

export type WorkspaceFrame = { kind: "closed"; reason: string } | { kind: "detached" };

export function workspaceFrame(text: string): WorkspaceFrame | null {
  const message = frame(text);
  if (message?.closed === true) {
    return { kind: "closed", reason: typeof message.reason === "string" ? message.reason : "" };
  }
  if (message?.detached === true) return { kind: "detached" };
  return null;
}
