import { type InvokeArgs, invoke, isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

export const hostBridge = {
  isDesktop: isTauri,
  async invoke<Result>(command: string, args?: InvokeArgs): Promise<Result | undefined> {
    if (isTauri()) return invoke<Result>(command, args);
  },
  /** Follow an event the shell emits; the returned function stops following. */
  async listen(event: string, handler: (payload: unknown) => void): Promise<() => void> {
    if (!isTauri()) return () => undefined;
    return listen<unknown>(event, (message) => handler(message.payload));
  },
};
