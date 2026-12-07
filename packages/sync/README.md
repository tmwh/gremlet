# `@gremlet/sync`

## Phase A: SSE transport

Inject an `EventSourceFactory` into the caller. The default implementation, `createFetchEventSource(fetch?)`, returns an `open(request, handlers)` function that runs one connection to completion. It uses web-standard Fetch, readable byte streams, and UTF-8 decoding, with no DOM or runtime dependency.

- Supply the URL (including any `topics` and `cursors` query parameters), optional Fetch `init` options, and an optional abort signal. The transport uses GET and sets `Accept: text/event-stream`; it preserves other headers and options, including `Authorization` and `credentials`. The runtime's cookie and CORS policies still apply.
- `onEvent({ type, data, id? })` receives each complete frame with data, in wire order. Data is raw text with multiline values joined by newlines. The default type is `message`. The ID is present only when the frame carries an explicit valid SSE ID, so an ID-less delta does not look durable.
- `onCursor(id)` receives explicit IDs from complete frames, including ID-only frames and empty IDs (clear). An event's cursor is reported only after `onEvent` succeeds. To resume, pass an opaque ID as `lastEventId` on the next open (sent as `Last-Event-ID`), or put the per-topic cursors in the URL. An empty `lastEventId` removes that header, and omitting it leaves caller headers unchanged.
- `onRetry(milliseconds)` reports valid SSE retry hints, capped at `Number.MAX_SAFE_INTEGER`; it starts no timer. Each open resolves to `eof` at normal stream end, `stopped` for HTTP 204, or `aborted` on cancellation. Invalid status/media type or a missing body rejects with `EventSourceResponseError` (including the HTTP status); network, stream, and handler errors propagate. Aborting cancels a pending read and prevents further delivery; it does not interrupt a callback already running.

## Phase B handoff

Once the server provides the auth and stream handoff and its live endpoint, the caller can supply the instance URL and auth, multiplex topics over one connection, and reopen with bounded backoff and persisted per-instance/per-topic cursors. Confirm cursor grammar and resume precedence against the server before encoding cursors or decoding IDs. Validate the event schemas against the server handoff before implementing reset-driven REST recovery, cache normalization and list invalidation, transcript reduction, or optimistic reconciliation. None of those policies are part of this transport.
