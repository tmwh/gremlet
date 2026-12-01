import type { components } from "@gremlet/api-client";
import { type EventSourceFactory, EventSourceResponseError } from "@gremlet/sync";

type Schemas = components["schemas"];
export type TranscriptEvent = Schemas["TranscriptEvent"];
export type LiveItem = Pick<
  Schemas["StreamDelta"],
  "agent" | "item_id" | "kind" | "run_id" | "text"
>;
export type FeedStatus = "loading" | "live" | "reconnecting" | "unauthorized" | "error";

export type FeedSnapshot = {
  events: readonly TranscriptEvent[];
  live: readonly LiveItem[];
  status: FeedStatus;
  connectedAt?: number;
};

type Connection = { url: URL; init: Omit<RequestInit, "method" | "body" | "signal"> };

export type FeedOptions = {
  issueId: string;
  load: (after: number, signal: AbortSignal) => Promise<Schemas["TranscriptPage"]>;
  connect: () => Promise<Connection>;
  open: EventSourceFactory;
  onDurable?: (event: TranscriptEvent) => void;
  retryMs?: (attempt: number) => number;
};

const completes = new Set(["message", "reasoning"]);

export class TranscriptFeed {
  private events: TranscriptEvent[] = [];
  private live = new Map<string, LiveItem>();
  private status: FeedStatus = "loading";
  private connectedAt?: number;
  private snapshot: FeedSnapshot = { events: [], live: [], status: "loading" };
  private listeners = new Set<() => void>();

  constructor(private readonly options: FeedOptions) {}

  subscribe = (listener: () => void) => {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  };

  getSnapshot = () => this.snapshot;

  get lastSeq() {
    return this.events.at(-1)?.seq ?? 0;
  }

  private publish() {
    this.snapshot = {
      events: this.events,
      live: [...this.live.values()],
      status: this.status,
      connectedAt: this.connectedAt,
    };
    for (const listener of this.listeners) listener();
  }

  private add(event: TranscriptEvent) {
    if (event.seq <= this.lastSeq) return false;
    this.events = [...this.events, event];
    if (completes.has(event.kind) && event.item_id) this.live.delete(event.item_id);
    this.options.onDurable?.(event);
    return true;
  }

  private async catchUp(signal: AbortSignal) {
    let after: number | null = this.lastSeq;
    while (after !== null && !signal.aborted) {
      const page = await this.options.load(after, signal);
      for (const event of page.items) this.add(event);
      after = page.next_after ?? null;
      if (page.items.length === 0) break;
    }
  }

  async run(signal: AbortSignal) {
    let attempt = 0;
    while (!signal.aborted) {
      try {
        await this.catchUp(signal);
        if (signal.aborted) return;
        this.publish();
        const { url, init } = await this.options.connect();
        const topic = `issue:${this.options.issueId}`;
        url.searchParams.set("topics", topic);
        const result = await this.options.open(
          { url, init, signal, lastEventId: `${topic}:${this.lastSeq}` },
          {
            onEvent: async ({ type, data }) => {
              if (signal.aborted) return;
              if (type === "ready") {
                attempt = 0;
                this.status = "live";
                this.connectedAt = Date.now();
                this.live.clear();
                this.publish();
                return;
              }
              if (type === "heartbeat") return;
              let payload: Record<string, unknown>;
              try {
                payload = JSON.parse(data);
              } catch {
                return;
              }
              if (payload.topic !== topic) return;
              if (type === "transcript") {
                const event = payload as unknown as TranscriptEvent;
                if (event.seq > this.lastSeq + 1) await this.catchUp(signal);
                if (this.add(event)) this.publish();
              } else if (type === "snapshot" || type === "delta") {
                const delta = payload as unknown as LiveItem;
                const known = this.live.get(delta.item_id);
                if (
                  this.events.some(
                    (event) => event.item_id === delta.item_id && completes.has(event.kind),
                  )
                )
                  return;
                this.live.set(delta.item_id, {
                  agent: delta.agent,
                  item_id: delta.item_id,
                  kind: delta.kind,
                  run_id: delta.run_id,
                  text: type === "delta" && known ? known.text + delta.text : delta.text,
                });
                this.publish();
              } else if (type === "reset") {
                this.events = [];
                this.live.clear();
                await this.catchUp(signal);
                this.publish();
              }
            },
          },
        );
        if (result !== "eof") return;
      } catch (error) {
        if (signal.aborted) return;
        if (error instanceof EventSourceResponseError && error.status === 401) {
          this.status = "unauthorized";
          this.publish();
          return;
        }
        if (
          error instanceof EventSourceResponseError &&
          (error.status === 403 || error.status === 404)
        ) {
          this.status = "error";
          this.publish();
          return;
        }
      }
      if (signal.aborted) return;
      this.status = "reconnecting";
      this.publish();
      attempt += 1;
      await new Promise<void>((resolve) => {
        const timer = setTimeout(
          done,
          this.options.retryMs?.(attempt) ?? Math.min(500 * 2 ** (attempt - 1), 15_000),
        );
        signal.addEventListener("abort", done, { once: true });
        function done() {
          clearTimeout(timer);
          signal.removeEventListener("abort", done);
          resolve();
        }
      });
    }
  }
}
