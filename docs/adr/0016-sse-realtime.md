# ADR-0016: Server-Sent Events with cursors for client realtime; WebSocket only for terminals

- Status: Proposed (approved together with the architecture document)
- Date: 2026-11-30
- Architecture: section 11.5

## Context

API-2: streaming of run and issue events "over SSE or WebSocket with resume from a cursor". CLI-1: changes appear on every client within one second. Clients include browsers, a PWA on phones, later React Native, and third-party API users. The platform sits behind arbitrary reverse proxies.

## Decision

Clients receive events over one SSE connection that multiplexes topics (the organization change feed and any number of issue transcripts), each with its own cursor carried in the event id. Commands are REST calls. WebSocket is used only for bidirectional byte streams: terminals.

## Alternatives considered

- **WebSocket for everything.** Bidirectional, but resume, authentication, backpressure, and multiplexing all have to be designed and documented as a custom protocol, and it is harder for third parties to consume.
- **Long polling.** Works everywhere, but cannot meet the 500 ms latency requirement economically.
- **WebTransport or HTTP/3 streams.** Not yet dependable across browsers and proxies.

## Consequences

- Reconnect and resume use the browser's own Last-Event-ID behaviour.
- Proxies must not buffer responses; the operator guide covers the common ones.
- React Native needs an event-source implementation; the sync package takes one as a parameter.
