import { hostBridge } from "../host-bridge";
import { setDesktopInstanceUrl } from "../instance-config";
import type { AttentionReport } from "./attention-report";

export type WorkerPhase =
  | "not_paired"
  | "pairing"
  | "connecting"
  | "online"
  | "offline"
  | "running_elsewhere";

export interface PairingInfo {
  pairing_id: string;
  code: string;
  hostname: string;
  key_fingerprint: string;
  expires_at: number;
}

export interface WorkerView {
  phase: WorkerPhase;
  detail: string | null;
  server_url: string | null;
  worker_id: string | null;
  key_fingerprint: string | null;
  pairing: PairingInfo | null;
}

/** The desktop app's whole IPC surface; each command is on the Rust side's allowlist. */
export const desktop = {
  workerStatus: () => hostBridge.invoke<WorkerView>("worker_status"),
  startPairing: () => hostBridge.invoke<PairingInfo>("start_pairing"),
  cancelPairing: () => hostBridge.invoke<null>("cancel_pairing"),
  async apiToken(): Promise<string | null> {
    return (await hostBridge.invoke<string | null>("api_token")) ?? null;
  },
  storeApiToken: (token: string) => hostBridge.invoke<null>("store_api_token", { token }),
  clearApiToken: () => hostBridge.invoke<null>("clear_api_token"),
  reportAttention: (report: AttentionReport) =>
    hostBridge.invoke<null>("report_attention", { report }),
  quitApp: () => hostBridge.invoke<null>("quit_app"),
  async saveInstanceUrl(url: string): Promise<string> {
    const origin = await hostBridge.invoke<string>("set_instance_url", { url });
    if (origin === undefined) throw new Error("The instance can only be set in the desktop app.");
    setDesktopInstanceUrl(origin);
    return origin;
  },
};
