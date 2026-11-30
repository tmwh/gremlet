import { hostBridge } from "../host-bridge";
import { setDesktopInstanceUrl } from "../instance-config";

export type WorkerPhase =
  | "not_paired"
  | "pairing"
  | "connecting"
  | "online"
  | "offline"
  | "running_elsewhere";

export interface PairingInfo {
  pairing_id: string;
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
  async saveInstanceUrl(url: string): Promise<string> {
    const origin = await hostBridge.invoke<string>("set_instance_url", { url });
    if (origin === undefined) throw new Error("The instance can only be set in the desktop app.");
    setDesktopInstanceUrl(origin);
    return origin;
  },
};
