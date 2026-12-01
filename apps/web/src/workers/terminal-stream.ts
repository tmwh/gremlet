import type { components } from "@gremlet/api-client";

export const terminalProtocol = "gremlet-terminal.v1";

export function signInSocketUrl(origin: string, terminal: components["schemas"]["SignInTerminal"]) {
  if (
    !/^[-_a-z0-9]+$/i.test(terminal.terminal_id) ||
    terminal.stream_path !== `/terminal/v1/sign-in/${terminal.terminal_id}` ||
    !/^gst_[a-f0-9]{32}_[a-z0-9_-]+$/i.test(terminal.ticket)
  ) {
    throw new Error("Invalid sign-in terminal.");
  }
  const url = new URL(terminal.stream_path, origin);
  if (url.protocol !== "https:" && url.protocol !== "http:") {
    throw new Error("Invalid sign-in instance.");
  }
  url.protocol = url.protocol === "https:" ? "wss:" : "ws:";
  return url;
}

export function signInExit(text: string): number | null {
  try {
    const message: unknown = JSON.parse(text);
    if (
      message &&
      typeof message === "object" &&
      "closed" in message &&
      message.closed === true &&
      "exit_code" in message &&
      typeof message.exit_code === "number" &&
      Number.isSafeInteger(message.exit_code)
    ) {
      return message.exit_code;
    }
  } catch {}
  return null;
}
