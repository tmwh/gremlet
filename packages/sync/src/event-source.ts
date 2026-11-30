export interface ServerSentEvent {
  type: string;
  data: string;
  id?: string;
}

export interface EventSourceRequest {
  url: string | URL;
  init?: Omit<RequestInit, "method" | "body" | "signal">;
  signal?: AbortSignal;
  lastEventId?: string;
}

export interface EventSourceHandlers {
  onEvent: (event: ServerSentEvent) => void | Promise<void>;
  onCursor?: (id: string) => void;
  onRetry?: (milliseconds: number) => void;
}

export type EventSourceResult = "eof" | "stopped" | "aborted";

export type EventSourceFactory = (
  request: EventSourceRequest,
  handlers: EventSourceHandlers,
) => Promise<EventSourceResult>;

export class EventSourceResponseError extends Error {
  constructor(
    readonly status: number,
    message: string,
  ) {
    super(message);
    this.name = "EventSourceResponseError";
  }
}

export function createFetchEventSource(
  fetcher: typeof fetch = globalThis.fetch,
): EventSourceFactory {
  return async ({ url, init, signal, lastEventId }, handlers) => {
    if (signal?.aborted) return "aborted";

    const headers = new Headers(init?.headers);
    headers.set("Accept", "text/event-stream");
    if (lastEventId === "") headers.delete("Last-Event-ID");
    else if (lastEventId !== undefined) headers.set("Last-Event-ID", lastEventId);

    let response: Response;
    try {
      response = await fetcher(url, { ...init, headers, method: "GET", signal });
    } catch (error) {
      if (signal?.aborted) return "aborted";
      throw error;
    }

    const contentType = response.headers.get("content-type")?.split(";")[0]?.trim().toLowerCase();
    if (signal?.aborted || response.status !== 200 || contentType !== "text/event-stream") {
      void response.body?.cancel().catch(() => {});
      if (signal?.aborted) return "aborted";
      if (response.status === 204) return "stopped";
      throw new EventSourceResponseError(
        response.status,
        response.status === 200 ? "Expected a text/event-stream response" : "SSE request failed",
      );
    }
    if (!response.body) {
      throw new EventSourceResponseError(response.status, "SSE response has no body");
    }

    const reader = response.body.getReader();
    const cancel = () => {
      void reader.cancel().catch(() => {});
    };
    signal?.addEventListener("abort", cancel, { once: true });

    const decoder = new TextDecoder();
    let lineParts: string[] = [];
    let skipLf = false;
    let data: string[] = [];
    let type = "";
    let id: string | undefined;
    try {
      while (!signal?.aborted) {
        const { done, value } = await reader.read();
        if (signal?.aborted) return "aborted";
        if (done) return "eof";

        let text = decoder.decode(value, { stream: true });
        if (text === "") continue;
        if (skipLf && text.startsWith("\n")) text = text.slice(1);
        skipLf = text.endsWith("\r");

        let start = 0;
        for (const ending of text.matchAll(/\r\n?|\n/g)) {
          if (signal?.aborted) return "aborted";
          const end = ending.index;
          const tail = text.slice(start, end);
          const line = lineParts.length === 0 ? tail : lineParts.join("") + tail;
          lineParts = [];
          start = end + ending[0].length;

          if (line === "") {
            if (data.length > 0) {
              await handlers.onEvent({
                type: type || "message",
                data: data.join("\n"),
                ...(id === undefined ? {} : { id }),
              });
            }
            if (signal?.aborted) return "aborted";
            if (id !== undefined) handlers.onCursor?.(id);
            data = [];
            type = "";
            id = undefined;
            continue;
          }

          const colon = line.indexOf(":");
          const field = colon === -1 ? line : line.slice(0, colon);
          const valueStart = colon + (line[colon + 1] === " " ? 2 : 1);
          const value = colon === -1 ? "" : line.slice(valueStart);
          if (field === "data") data.push(value);
          else if (field === "event") type = value;
          else if (field === "id" && !value.includes("\0")) id = value;
          else if (field === "retry" && /^[0-9]+$/.test(value)) {
            handlers.onRetry?.(Math.min(Number(value), Number.MAX_SAFE_INTEGER));
          }
        }
        if (start < text.length) lineParts.push(text.slice(start));
      }
      return "aborted";
    } catch (error) {
      if (signal?.aborted) return "aborted";
      throw error;
    } finally {
      signal?.removeEventListener("abort", cancel);
      cancel();
      reader.releaseLock();
    }
  };
}
