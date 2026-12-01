import type { EventSourceFactory } from "@gremlet/sync";
import { expect, test, vi } from "vitest";
import { type TranscriptEvent, TranscriptFeed } from "./transcript-feed";

const issueId = "iss_feed";
const topic = `issue:${issueId}`;
const event = (seq: number, kind = "message", item_id = `item${seq}`, text = `text ${seq}`) =>
  ({
    seq,
    kind,
    item_id,
    run_id: "run_1",
    agent: "sga_lead",
    backfilled: false,
    occurred_at: "2026-12-01T10:00:00Z",
    payload: { text },
  }) as TranscriptEvent;
const sse = (type: string, data: unknown) => ({ type, data: JSON.stringify(data) });

test("US-13.1 resumes from the last sequence after a dropped connection without gaps or duplicates", async () => {
  const cursors: (string | undefined)[] = [];
  const connections: ((
    emit: (e: { type: string; data: string }) => Promise<void>,
  ) => Promise<"eof">)[] = [
    async (emit) => {
      await emit(sse("ready", { cursors: {} }));
      await emit(sse("transcript", { ...event(3), topic }));
      await emit(
        sse("delta", {
          topic,
          item_id: "item4",
          agent: "lead",
          kind: "message",
          run_id: "run_1",
          text: "par",
        }),
      );
      throw new Error("connection dropped");
    },
    async (emit) => {
      await emit(sse("ready", { cursors: {} }));
      await emit(sse("transcript", { ...event(3), topic }));
      await emit(
        sse("snapshot", {
          topic,
          item_id: "item4",
          agent: "lead",
          kind: "message",
          run_id: "run_1",
          text: "partial",
        }),
      );
      await emit(
        sse("delta", {
          topic,
          item_id: "item4",
          agent: "lead",
          kind: "message",
          run_id: "run_1",
          text: " text",
        }),
      );
      await emit(sse("transcript", { ...event(4, "message", "item4", "partial text"), topic }));
      await emit(sse("transcript", { ...event(5), topic: "issue:iss_other" }));
      return "eof";
    },
  ];
  const controller = new AbortController();
  const states: string[] = [];
  const open: EventSourceFactory = async ({ lastEventId }, { onEvent }) => {
    cursors.push(lastEventId);
    const next = connections.shift();
    if (!next) {
      controller.abort();
      return "aborted";
    }
    return next(async (e) => {
      await onEvent(e);
      const live = feed
        .getSnapshot()
        .live.map((item) => item.text)
        .join();
      if (live) states.push(live);
    });
  };
  const load = vi.fn(async (after: number) =>
    after === 0
      ? { items: [event(1), event(2)], next_after: null }
      : { items: [], next_after: null },
  );
  const durable: number[] = [];
  const feed = new TranscriptFeed({
    issueId,
    load,
    open,
    connect: async () => ({ url: new URL("https://example.test/v1/stream"), init: {} }),
    onDurable: (e) => durable.push(e.seq),
    retryMs: () => 0,
  });
  await feed.run(controller.signal);

  expect(cursors).toEqual([`${topic}:2`, `${topic}:3`, `${topic}:4`]);
  expect(feed.getSnapshot().events.map(({ seq }) => seq)).toEqual([1, 2, 3, 4]);
  expect(durable).toEqual([1, 2, 3, 4]);
  expect(states).toEqual(["par", "partial", "partial text"]);
  expect(feed.getSnapshot().live).toEqual([]);
});

test("fills a gap from the transcript before applying a later event", async () => {
  const controller = new AbortController();
  const load = vi.fn(async (after: number) => {
    if (after === 0) return { items: [event(1)], next_after: null };
    if (after === 1) return { items: [event(2), event(3)], next_after: null };
    return { items: [], next_after: null };
  });
  const feed = new TranscriptFeed({
    issueId,
    load,
    connect: async () => ({ url: new URL("https://example.test/v1/stream"), init: {} }),
    open: async (_request, { onEvent }) => {
      await onEvent(sse("ready", { cursors: {} }));
      await onEvent(sse("transcript", { ...event(4), topic }));
      controller.abort();
      return "aborted";
    },
  });
  await feed.run(controller.signal);
  expect(feed.getSnapshot().events.map(({ seq }) => seq)).toEqual([1, 2, 3, 4]);
  expect(load).toHaveBeenCalledWith(1, controller.signal);
});
