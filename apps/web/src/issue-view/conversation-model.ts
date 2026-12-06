import type { components } from "@gremlet/api-client";
import { codexChanges, type FileChange, fileChangesOf } from "./file-changes";
import type { LiveItem, TranscriptEvent } from "./transcript-feed";

type Schemas = components["schemas"];
export type Comment = Schemas["Comment"];

export type Step = {
  id: string;
  kind: "tool" | "reasoning" | "subagent" | "permission";
  agent: string | null;
  name: string;
  target: string;
  text?: string;
  changes?: FileChange[];
  status: "running" | "ok" | "error" | "denied" | "interrupted" | "done";
  durationMs?: number;
  at: string;
  streaming?: boolean;
};

export type RunEntry = {
  type: "run";
  id: string;
  number: number;
  sources: string[];
  startedAt: string;
  endedAt?: string;
  outcome?: string;
  detail?: string | null;
  note?: string | null;
  durationMs?: number;
  tokens: number;
  compactions: number;
  /** The run began a new session, because the issue's earlier one could not be resumed. */
  newSession: boolean;
};

export const SESSION_RESEEDED = "session_reseeded";

export type Entry =
  | RunEntry
  | {
      type: "message";
      id: string;
      runId: string;
      agent: string | null;
      text: string;
      at: string;
      streaming: boolean;
    }
  | {
      type: "work";
      id: string;
      runId: string;
      steps: Step[];
      startedAt: string;
      endedAt: string;
      live: boolean;
    }
  | { type: "comment"; id: string; comment: Comment; readAt?: { runId: string; source: string } }
  | { type: "notice"; id: string; level: string; code: string; text: string; at: string }
  | {
      type: "compaction";
      id: string;
      agent: string | null;
      trigger: "auto" | "manual" | null;
      tokensBefore: number | null;
      tokensAfter: number | null;
      summary: string;
      at: string;
    }
  | {
      type: "permission";
      id: string;
      agent: string | null;
      agentLabel: string;
      tool: string;
      target: string;
      allowed: boolean;
      decidedBy: string;
      rule: string;
      at: string;
    };

const record = (value: unknown): Record<string, unknown> =>
  value && typeof value === "object" && !Array.isArray(value)
    ? (value as Record<string, unknown>)
    : {};
const text = (value: unknown) => (typeof value === "string" ? value : "");

export function stepTarget(input: unknown): string {
  const fields = record(input);
  for (const key of ["command", "path", "file_path", "url", "query", "pattern", "body", "title"]) {
    const value = fields[key];
    if (typeof value === "string" && value.trim()) return value.trim().split("\n")[0] ?? "";
  }
  const first = Object.values(fields).find((value) => typeof value === "string" && value.trim());
  if (typeof first === "string") return first.trim().split("\n")[0] ?? "";
  return input === undefined || input === null ? "" : JSON.stringify(input).slice(0, 120);
}

function permissionTarget(value: unknown): string {
  const target = record(value);
  if (Array.isArray(target.paths))
    return target.paths.filter((path) => typeof path === "string").join(", ");
  if (typeof target.command === "string")
    return `${target.command}${target.truncated === true ? "…" : ""}${typeof target.cwd === "string" ? ` (in ${target.cwd})` : ""}`;
  if (typeof target.server === "string")
    return typeof target.tool === "string" ? `${target.server}/${target.tool}` : target.server;
  return "";
}

export function isUnread(comment: Comment, hasTeam: boolean, liveSince?: string) {
  if (comment.author_agent_id) return false;
  if (comment.delivery_state === "pending") return hasTeam;
  return (
    comment.delivery_state === "delivered" &&
    (comment.delivery === "steer" || comment.delivery === "interrupt") &&
    liveSince !== undefined &&
    comment.created_at >= liveSince
  );
}

export function buildConversation({
  events,
  comments,
  live,
  hasTeam,
  liveSince,
}: {
  events: readonly TranscriptEvent[];
  comments: readonly Comment[];
  live: readonly LiveItem[];
  hasTeam: boolean;
  liveSince?: string;
}): Entry[] {
  const entries: Entry[] = [];
  const runs = new Map<string, RunEntry>();
  const shown = comments.filter(
    (comment) =>
      comment.author_member_id &&
      comment.delivery_state !== "canceled" &&
      !isUnread(comment, hasTeam, liveSince),
  );
  const byId = new Map(shown.map((comment) => [comment.id, comment]));
  const placed = new Set<string>();
  const referenced = new Set<string>();
  for (const event of events) {
    const id = text(record(event.payload).comment_id);
    if (id && (event.kind === "steer.accepted" || event.kind === "input")) referenced.add(id);
  }
  const waiting = shown
    .filter((comment) => !referenced.has(comment.id))
    .sort((a, b) => a.created_at.localeCompare(b.created_at));
  let work: Extract<Entry, { type: "work" }> | undefined;
  const requested = new Map<string, { tool: string; target: string }>();
  const decided = new Map<string, Extract<Entry, { type: "permission" }>>();
  const tools = new Map<string, Step>();

  const placeComment = (comment: Comment, readAt?: { runId: string; source: string }) => {
    if (placed.has(comment.id)) return;
    placed.add(comment.id);
    work = undefined;
    entries.push({ type: "comment", id: comment.id, comment, readAt });
  };
  const flushBefore = (at: string) => {
    while (waiting[0] && waiting[0].created_at <= at) {
      const next = waiting.shift();
      if (next) placeComment(next);
    }
  };
  const workFor = (event: { run_id: string; occurred_at: string }, id: string) => {
    if (!work || work.runId !== event.run_id) {
      work = {
        type: "work",
        id: `work-${id}`,
        runId: event.run_id,
        steps: [],
        startedAt: event.occurred_at,
        endedAt: event.occurred_at,
        live: !runs.get(event.run_id)?.endedAt,
      };
      entries.push(work);
    }
    work.endedAt = event.occurred_at;
    return work;
  };

  for (const event of events) {
    const payload = record(event.payload);
    flushBefore(event.occurred_at);
    switch (event.kind) {
      case "run.started": {
        if (runs.has(event.run_id)) break;
        const run: RunEntry = {
          type: "run",
          id: event.run_id,
          number: runs.size + 1,
          sources: Array.isArray(payload.inputs) ? payload.inputs.map(text) : [],
          startedAt: event.occurred_at,
          tokens: 0,
          compactions: 0,
          newSession: false,
        };
        runs.set(event.run_id, run);
        work = undefined;
        entries.push(run);
        break;
      }
      case "run.ended": {
        const run = runs.get(event.run_id);
        if (run) {
          run.endedAt = event.occurred_at;
          run.outcome = text(payload.outcome) || undefined;
          run.detail = text(payload.outcome_detail) || null;
          run.note = text(payload.note) || null;
          run.durationMs =
            typeof payload.duration_ms === "number" ? payload.duration_ms : undefined;
        }
        for (const entry of entries) {
          if (entry.type === "work" && entry.runId === event.run_id) entry.live = false;
        }
        for (const step of tools.values())
          if (step.status === "running") step.status = "interrupted";
        work = undefined;
        break;
      }
      case "message":
        work = undefined;
        entries.push({
          type: "message",
          id: `event-${event.seq}`,
          runId: event.run_id,
          agent: event.agent ?? null,
          text: text(payload.text),
          at: event.occurred_at,
          streaming: false,
        });
        break;
      case "input":
      case "steer.accepted": {
        const comment = byId.get(text(payload.comment_id));
        const source = event.kind === "steer.accepted" ? "steer" : text(payload.source);
        if (comment) placeComment(comment, { runId: event.run_id, source });
        break;
      }
      case "reasoning":
        workFor(event, String(event.seq)).steps.push({
          id: `event-${event.seq}`,
          kind: "reasoning",
          agent: event.agent ?? null,
          name: "reasoning",
          target: "",
          text: text(payload.text),
          status: "done",
          at: event.occurred_at,
        });
        break;
      case "tool.call": {
        const name = text(payload.name) || "tool";
        const changes = fileChangesOf(name, payload.input);
        const step: Step = {
          id: event.item_id || `event-${event.seq}`,
          kind: "tool",
          agent: event.agent ?? null,
          name,
          target: changes ? changes.map((file) => file.path).join(", ") : stepTarget(payload.input),
          changes,
          status: "running",
          at: event.occurred_at,
        };
        tools.set(step.id, step);
        workFor(event, String(event.seq)).steps.push(step);
        break;
      }
      case "tool.result": {
        const step = tools.get(event.item_id);
        if (!step) break;
        const status = text(payload.status);
        step.status =
          status === "error" || status === "denied" || status === "interrupted" ? status : "ok";
        step.text = text(payload.output) || undefined;
        const reported = Array.isArray(payload.changes) ? codexChanges(payload.changes) : [];
        if (reported.length > 0) {
          step.changes = reported;
          step.target = reported.map((file) => file.path).join(", ");
        }
        step.durationMs =
          typeof payload.duration_ms === "number"
            ? payload.duration_ms
            : Math.max(0, Date.parse(event.occurred_at) - Date.parse(step.at));
        workFor(event, String(event.seq));
        break;
      }
      case "subagent.started":
        workFor(event, String(event.seq)).steps.push({
          id: `event-${event.seq}`,
          kind: "subagent",
          agent: event.agent ?? null,
          name: text(payload.handle) || text(payload.native_ref) || "subagent",
          target: text(record(payload.brief).task) || stepTarget(payload.brief),
          status: "running",
          at: event.occurred_at,
        });
        break;
      case "subagent.ended": {
        const name = text(payload.native_ref);
        const step = work?.steps.findLast((s) => s.kind === "subagent" && s.status === "running");
        if (step) {
          step.status = "done";
          step.text = text(payload.result) || undefined;
          step.durationMs = Math.max(0, Date.parse(event.occurred_at) - Date.parse(step.at));
        } else if (name) workFor(event, String(event.seq));
        break;
      }
      case "permission.requested":
        requested.set(text(payload.id), {
          tool: text(payload.tool),
          target: stepTarget(payload.input),
        });
        workFor(event, String(event.seq)).steps.push({
          id: `event-${event.seq}`,
          kind: "permission",
          agent: event.agent ?? null,
          name: text(payload.tool) || "permission",
          target: stepTarget(payload.input),
          status: "done",
          at: event.occurred_at,
        });
        break;
      case "permission.decided": {
        const id = text(payload.id);
        const asked = requested.get(id);
        const line = {
          type: "permission" as const,
          id: `event-${event.seq}`,
          agent: event.agent ?? null,
          agentLabel: text(payload.agent),
          tool: text(payload.tool) || asked?.tool || "",
          target: permissionTarget(payload.target) || asked?.target || "",
          allowed: (text(record(payload.decision).decision) || text(payload.decision)) === "allow",
          decidedBy: text(payload.decided_by),
          rule: text(payload.rule),
          at: event.occurred_at,
        };
        const earlier = id ? decided.get(id) : undefined;
        if (!earlier) {
          entries.push(line);
          if (id) decided.set(id, line);
        } else if (!earlier.decidedBy && line.decidedBy)
          Object.assign(earlier, line, { id: earlier.id });
        break;
      }
      case "notice": {
        work = undefined;
        const run = runs.get(event.run_id);
        if (run && payload.code === SESSION_RESEEDED) run.newSession = true;
        entries.push({
          type: "notice",
          id: `event-${event.seq}`,
          level: text(payload.level) || "info",
          code: text(payload.code),
          text: text(payload.text),
          at: event.occurred_at,
        });
        break;
      }
      case "compaction": {
        work = undefined;
        const run = runs.get(event.run_id);
        if (run) run.compactions += 1;
        const count = (value: unknown) => (typeof value === "number" ? value : null);
        entries.push({
          type: "compaction",
          id: `event-${event.seq}`,
          agent: event.agent ?? null,
          trigger:
            payload.trigger === "auto" || payload.trigger === "manual" ? payload.trigger : null,
          tokensBefore: count(payload.tokens_before),
          tokensAfter: count(payload.tokens_after),
          summary: text(payload.summary),
          at: event.occurred_at,
        });
        break;
      }
      case "usage": {
        const run = runs.get(event.run_id);
        if (run) {
          const input = Number(payload.input_tokens) || 0;
          const output = Number(payload.output_tokens) || 0;
          run.tokens += input + output;
        }
        break;
      }
    }
  }
  for (const comment of waiting) placeComment(comment);
  for (const comment of shown) placeComment(comment);
  for (const item of live) {
    if (item.kind === "reasoning") {
      workFor({ run_id: item.run_id, occurred_at: work?.endedAt ?? "" }, item.item_id).steps.push({
        id: `live-${item.item_id}`,
        kind: "reasoning",
        agent: null,
        name: "reasoning",
        target: "",
        text: item.text,
        status: "running",
        at: work?.endedAt ?? "",
        streaming: true,
      });
    } else {
      work = undefined;
      entries.push({
        type: "message",
        id: `live-${item.item_id}`,
        runId: item.run_id,
        agent: item.agent,
        text: item.text,
        at: "",
        streaming: true,
      });
    }
  }
  return entries;
}

export type SessionFilter = {
  agent?: string;
  steps: boolean;
  reasoning: boolean;
  output: boolean;
};

export const wholeSession: SessionFilter = { steps: true, reasoning: false, output: false };

export function filterSession(
  entries: Entry[],
  filter: SessionFilter,
  isAgent: (agent: string | null) => boolean,
): Entry[] {
  return entries.flatMap((entry): Entry[] => {
    if (entry.type === "work") {
      if (!filter.steps) return [];
      if (!filter.agent) return [entry];
      const steps = entry.steps.filter((step) => isAgent(step.agent));
      return steps.length ? [{ ...entry, steps }] : [];
    }
    if (!filter.agent || entry.type === "run") return [entry];
    if (entry.type === "comment") return [];
    // A new session is every agent's: each of them works from the record, not from its memory.
    if (entry.type === "notice") return entry.code === SESSION_RESEEDED ? [entry] : [];
    return isAgent(entry.agent) ? [entry] : [];
  });
}
