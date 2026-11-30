import { type InvokeArgs, invoke, isTauri } from "@tauri-apps/api/core";

export const hostBridge = {
  isDesktop: isTauri,
  async invoke<Result>(command: string, args?: InvokeArgs): Promise<Result | undefined> {
    if (isTauri()) return invoke<Result>(command, args);
  },
};
