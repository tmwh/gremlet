import { describe, expect, it, vi } from "vitest";
import { createFetchEventSource, type EventSourceHandlers, type ServerSentEvent } from "./index";

const url = "https://example.test/v1/stream?topics=org";
const encoder = new TextEncoder();

function deferred() {
  let resolve!: () => void;
  const promise = new Promise<void>((done) => {
    resolve = done;
  });
  return { promise, resolve };
}

function stream(...chunks: (string | Uint8Array)[]) {
  return new Response(
    new ReadableStream<Uint8Array>({
      start(controller) {
        for (const chunk of chunks) {
          controller.enqueue(typeof chunk === "string" ? encoder.encode(chunk) : chunk);
        }
        controller.close();
      },
    }),
    { headers: { "content-type": "text/event-stream; charset=utf-8" } },
  );
}

function collect() {
  const events: ServerSentEvent[] = [];
  const handlers = {
    onEvent: vi.fn((event: ServerSentEvent) => {
      events.push(event);
    }),
    onCursor: vi.fn<(id: string) => void>(),
    onRetry: vi.fn<(milliseconds: number) => void>(),
  } satisfies EventSourceHandlers;
  return { events, handlers };
}

describe("createFetchEventSource", () => {
  it("parses UTF-8 one byte at a time, with all line endings and SSE fields", async () => {
    const bytes = encoder.encode(
      "\uFEFF: keepalive\r\n" +
        "unknown: ignored\r" +
        "id: org:88213\r\n" +
        "event: snapshot\n" +
        "data: café 🦎\n" +
        "data:  second: line\r\n\r\n" +
        "event: delta\rdata: partial\r\r" +
        "event: reset\ndata\r\n\n" +
        "event: ignored-without-data\nid: org:88214\n\n" +
        "id: invalid\0id\ndata: default\n\n" +
        "retry: 0050\nretry: +500\nretry: 20.5\nretry: 99 \nretry:\n" +
        "id\n\n" +
        "id: org:88215\ndata: discarded at EOF\n",
    );
    const fetcher = vi.fn(async () => stream(...Array.from(bytes, (byte) => Uint8Array.of(byte))));
    const { events, handlers } = collect();

    await expect(createFetchEventSource(fetcher)({ url }, handlers)).resolves.toBe("eof");

    expect(events).toEqual([
      { type: "snapshot", data: "café 🦎\n second: line", id: "org:88213" },
      { type: "delta", data: "partial" },
      { type: "reset", data: "" },
      { type: "message", data: "default" },
    ]);
    expect(handlers.onCursor.mock.calls).toEqual([["org:88213"], ["org:88214"], [""]]);
    expect(handlers.onRetry.mock.calls).toEqual([[50]]);
    expect(fetcher).toHaveBeenCalledTimes(1);
  });

  it("passes caller auth and Fetch options through, and resumes on the next open", async () => {
    const fetcher = vi
      .fn<typeof fetch>()
      .mockImplementationOnce(async () => {
        return stream("id: org:21\ndata: event\n\n", "event: delta\ndata: text\n\n");
      })
      .mockImplementation(async () => stream());
    const open = createFetchEventSource(fetcher);
    const headers = new Headers({ Authorization: "Bearer test", Accept: "application/json" });
    const signal = new AbortController().signal;
    let cursor: string | undefined;

    await open(
      { url, init: { headers, redirect: "error" }, signal },
      {
        onEvent() {},
        onCursor(id) {
          cursor = id;
        },
      },
    );
    const first = fetcher.mock.calls[0]?.[1];
    expect(first).toMatchObject({ method: "GET", redirect: "error", signal });
    expect(new Headers(first?.headers).get("Authorization")).toBe("Bearer test");
    expect(new Headers(first?.headers).get("Accept")).toBe("text/event-stream");
    expect(new Headers(first?.headers).has("Last-Event-ID")).toBe(false);
    expect(headers.get("Accept")).toBe("application/json");
    expect(cursor).toBe("org:21");

    const resumeUrl = `${url}&cursors=org%3A21`;
    await open(
      { url: resumeUrl, init: { credentials: "include" }, lastEventId: cursor },
      {
        onEvent() {},
      },
    );
    const second = fetcher.mock.calls[1];
    expect(second?.[0]).toBe(resumeUrl);
    expect(second?.[1]?.credentials).toBe("include");
    expect(new Headers(second?.[1]?.headers).get("Last-Event-ID")).toBe("org:21");

    await open(
      { url, init: { headers: { "Last-Event-ID": "old" } }, lastEventId: "" },
      {
        onEvent() {},
      },
    );
    expect(new Headers(fetcher.mock.calls[2]?.[1]?.headers).has("Last-Event-ID")).toBe(false);
    expect(fetcher).toHaveBeenCalledTimes(3);
  });

  it("awaits event delivery before making the associated cursor available", async () => {
    const gate = deferred();
    const started = deferred();
    const open = createFetchEventSource(async () =>
      stream("id: 1\ndata: first\n\nid: 2\ndata: second\n\n"),
    );
    const seen: string[] = [];
    const result = open(
      { url },
      {
        async onEvent(event) {
          seen.push(event.data);
          if (event.id === "1") {
            started.resolve();
            await gate.promise;
          }
        },
        onCursor(id) {
          seen.push(id);
        },
      },
    );

    await started.promise;
    expect(seen).toEqual(["first"]);
    gate.resolve();
    await expect(result).resolves.toBe("eof");
    expect(seen).toEqual(["first", "1", "second", "2"]);
  });

  it("does not open an already cancelled stream", async () => {
    const fetcher = vi.fn(async () => stream());
    const signal = AbortSignal.abort();
    const { handlers } = collect();

    await expect(createFetchEventSource(fetcher)({ url, signal }, handlers)).resolves.toBe(
      "aborted",
    );
    expect(fetcher).not.toHaveBeenCalled();
  });

  it("returns aborted when Fetch rejects because the request was cancelled", async () => {
    const abort = new AbortController();
    const open = createFetchEventSource(
      (_url, init) =>
        new Promise<never>((_resolve, reject) => {
          init?.signal?.addEventListener("abort", () => reject(init.signal?.reason), {
            once: true,
          });
        }),
    );

    const { handlers } = collect();
    const result = open({ url, signal: abort.signal }, handlers);
    abort.abort();
    await expect(result).resolves.toBe("aborted");
  });

  it("cancels a pending read and releases the body without dispatching incomplete data", async () => {
    const reading = deferred();
    const cancel = vi.fn();
    const abort = new AbortController();
    const body = new ReadableStream<Uint8Array>(
      {
        start(controller) {
          controller.enqueue(encoder.encode("id: 1\ndata: incomplete\n"));
        },
        pull() {
          reading.resolve();
        },
        cancel,
      },
      { highWaterMark: 0 },
    );
    const open = createFetchEventSource(
      async () =>
        new Response(body, {
          headers: { "content-type": "text/event-stream" },
        }),
    );
    const { handlers } = collect();
    const result = open({ url, signal: abort.signal }, handlers);

    await reading.promise;
    abort.abort();

    await expect(result).resolves.toBe("aborted");
    expect(cancel).toHaveBeenCalledTimes(1);
    expect(body.locked).toBe(false);
    expect(handlers.onEvent).not.toHaveBeenCalled();
    expect(handlers.onCursor).not.toHaveBeenCalled();
  });

  it("does not commit a failed callback's cursor and releases the body", async () => {
    const cancel = vi.fn();
    const body = new ReadableStream<Uint8Array>({
      start(controller) {
        controller.enqueue(encoder.encode("id: 1\ndata: event\n\nid: 2\ndata: event\n\n"));
      },
      cancel,
    });
    const open = createFetchEventSource(
      async () =>
        new Response(body, {
          headers: { "content-type": "text/event-stream" },
        }),
    );
    const error = new Error("event could not be applied");
    const onEvent = vi.fn(async () => {
      throw error;
    });
    const onCursor = vi.fn();

    await expect(open({ url }, { onEvent, onCursor })).rejects.toBe(error);
    expect(onEvent).toHaveBeenCalledTimes(1);
    expect(onCursor).not.toHaveBeenCalled();
    expect(cancel).toHaveBeenCalledTimes(1);
    expect(body.locked).toBe(false);
  });

  it("reports 204 as an explicit stop and rejects bad statuses, media types, and missing bodies", async () => {
    const cancel = vi.fn();
    const responses = [
      new Response(null, { status: 204 }),
      new Response(new ReadableStream({ cancel }), { status: 401 }),
      new Response("html", { headers: { "content-type": "text/html" } }),
      new Response(null, { headers: { "content-type": "text/event-stream" } }),
    ];
    const { handlers } = collect();
    const source = (response: Response) =>
      createFetchEventSource(async () => response)({ url }, handlers);
    const [stop, unauthorized, wrongMediaType, missingBody] = responses.map(source);

    await expect(stop).resolves.toBe("stopped");
    await expect(unauthorized).rejects.toMatchObject({
      name: "EventSourceResponseError",
      status: 401,
    });
    await expect(wrongMediaType).rejects.toMatchObject({
      name: "EventSourceResponseError",
      status: 200,
    });
    await expect(missingBody).rejects.toMatchObject({
      status: 200,
      message: "SSE response has no body",
    });
    expect(cancel).toHaveBeenCalledTimes(1);
    expect(handlers.onEvent).not.toHaveBeenCalled();
  });
});
