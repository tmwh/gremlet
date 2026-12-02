import type { components } from "@gremlet/api-client";
import type { Step } from "./conversation-model";

type Schemas = components["schemas"];

export type Tone = "working" | "needs" | "waiting" | "paused" | "failed" | "idle";

export type RunStatus =
  | { kind: "none" }
  | {
      kind: "working";
      since: string;
      activity?: { agent: string | null; step?: Step; writing?: boolean };
    }
  | { kind: "ending" }
  | { kind: "offline"; worker: string; since?: string | null }
  | {
      kind: "queued";
      reason?: Schemas["RunBlockedReason"] | null;
      blockedBy?: string | null;
      provider?: string | null;
    }
  | { kind: "refused"; worker: string; reason: string }
  | { kind: "held"; hold: Schemas["Hold"] }
  | { kind: "stopped"; detail?: string | null; held: boolean }
  | { kind: "waiting"; waits: Schemas["Wait"][]; note?: string | null }
  | { kind: "needs"; note?: string | null }
  | { kind: "failed"; detail?: string | null; note?: string | null };

export function toneOf(status: RunStatus): Tone {
  switch (status.kind) {
    case "working":
    case "ending":
      return "working";
    case "needs":
      return "needs";
    case "waiting":
    case "queued":
      return "waiting";
    case "failed":
    case "refused":
      return "failed";
    case "held":
      return status.hold.reason === "moving" ? "waiting" : "paused";
    case "stopped":
    case "offline":
      return "paused";
    default:
      return "idle";
  }
}

const live = new Set<Schemas["RunState"]>(["starting", "running"]);

export function runStatus({
  issue,
  run,
  session,
  holds,
  waits,
  workers,
  steps,
  streaming,
  limitNotice,
  request,
}: {
  issue: Pick<Schemas["Issue"], "id" | "assignee_team_id" | "project_id">;
  run?: Schemas["Run"] | null;
  session?: Schemas["IssueSession"];
  holds: Schemas["Hold"][];
  waits: Schemas["Wait"][];
  workers: Schemas["Worker"][];
  steps: Step[];
  streaming?: string | null;
  limitNotice?: { text: string; at: string };
  request?: string;
}): RunStatus {
  const workerName = (id?: string) => workers.find((worker) => worker.id === id)?.name ?? id ?? "";
  const attempt = session?.runs.find((entry) => entry.id === run?.id)?.attempts.at(-1);
  const hold = holds.find(
    (entry) =>
      !entry.released_at &&
      ((entry.scope_type === "issue" && entry.scope_id === issue.id) ||
        (entry.scope_type === "team" && entry.scope_id === issue.assignee_team_id) ||
        (entry.scope_type === "project" && entry.scope_id === issue.project_id) ||
        entry.scope_type === "organization"),
  );
  if (run && run.state !== "ended") {
    if (run.state === "ending") return { kind: "ending" };
    if (live.has(run.state)) {
      if (attempt?.worker_link === "offline") {
        return {
          kind: "offline",
          worker: workerName(attempt.worker_id),
          since: attempt.worker_offline_since,
        };
      }
      const step = steps.findLast((entry) => entry.status === "running");
      return {
        kind: "working",
        since: run.started_at,
        activity:
          streaming !== undefined && streaming !== null
            ? { agent: streaming, writing: true }
            : step
              ? { agent: step.agent, step }
              : undefined,
      };
    }
    if (hold) return { kind: "held", hold };
    if (attempt?.phase === "rejected" && attempt.reject_reason) {
      return {
        kind: "refused",
        worker: workerName(attempt.worker_id),
        reason: attempt.reject_reason,
      };
    }
    return {
      kind: "queued",
      reason: run.blocked_reason,
      blockedBy: run.blocked_by_issue_id,
      provider: run.blocked_provider,
    };
  }
  if (request) return { kind: "needs", note: request };
  if (run?.outcome === "stopped")
    return { kind: "stopped", detail: run.outcome_detail, held: Boolean(hold) };
  if (hold) return { kind: "held", hold };
  if (run?.outcome === "needs_you") return { kind: "needs", note: run.note ?? run.outcome_detail };
  if (run?.outcome === "failed")
    return { kind: "failed", detail: run.outcome_detail, note: run.note };
  if (run?.outcome === "waiting" || waits.length > 0) {
    const limited =
      limitNotice && run?.started_at && Date.parse(limitNotice.at) >= Date.parse(run.started_at)
        ? limitNotice.text
        : undefined;
    return { kind: "waiting", waits, note: run?.note ?? run?.outcome_detail ?? limited };
  }
  return { kind: "none" };
}

export function defaultDelivery(status: RunStatus): Schemas["CommentDelivery"] {
  return status.kind === "working" || status.kind === "offline" ? "steer" : "trigger";
}
