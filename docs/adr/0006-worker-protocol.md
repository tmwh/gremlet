# ADR-0006: Worker protocol: one outbound WebSocket with Protocol Buffers, HTTPS for bulk data

- Status: Proposed (approved together with the architecture document)
- Date: 2026-11-30
- Architecture: section 4
- PRD decisions: D35 (the owner, 2026-11-30)

## Context

WRK-2: workers connect outbound, no inbound ports, behind NAT, "over one TLS connection". INS-9: the platform works behind the operator's reverse proxy. Section 10 of the PRD and WRK-19: one minor version of skew between worker and platform. The connection carries small urgent messages (steering, interrupts) and very large payloads (checkpoints).

## Decision

A worker holds one WebSocket to the platform for all messaging. Frames are Protocol Buffers messages generated with `prost`. Bulk data (session chunks, checkpoints, Drive files) is transferred with separate content-addressed HTTPS requests to the same origin, authenticated with the same short-lived worker token. Version skew is handled by negotiating the lower minor, gating behaviour on feature strings, and enforcing protobuf compatibility rules in CI with `buf breaking`.

## Alternatives considered

- **gRPC bidirectional streaming.** Native multiplexing and flow control, but needs end-to-end HTTP/2, which many reverse proxies and tunnels do not pass without special configuration.
- **Everything on the WebSocket, including blobs.** Honours "one TLS connection" literally, but a large upload delays an interrupt unless an application-level multiplexer with priorities is built, which is reimplementing HTTP/2.
- **JSON frames.** Easier to inspect, but compatibility across versions would rest on convention rather than on the encoding.
- **QUIC.** Blocked on many networks; no proxy story.

## Consequences

- Works wherever the web app works.
- With HTTP/2 to the proxy the blob requests share the WebSocket's TLS connection; with HTTP/1.1 they are additional outbound connections. The owner accepted this reading of "one TLS connection" (D35, PRD note N-1).
- The .proto files are the protocol's specification and are reviewed as such.
