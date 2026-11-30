# ADR-0017: Transcript: normalized durable events in Postgres, ephemeral deltas

- Status: Proposed (approved together with the architecture document)
- Date: 2026-11-30
- Architecture: section 11

## Context

RUN-10: the complete session of every agent on an issue, across all runs, readable live and afterwards. RUN-4 and section 10: output visible within 500 ms. Harnesses emit different event vocabularies and very high-frequency token deltas.

## Decision

Adapters translate native output into one event vocabulary. Complete items (messages, reasoning summaries, tool calls, tool results, subagent boundaries, usage) are durable events in `transcript_event`, numbered per issue at ingest under a row lock so that commit order equals sequence order. Token deltas are a separate, droppable class that is fanned out live and never stored. Unmapped native events are stored as `raw`. Large payloads go to object storage. At the end of each run the adapter reconciles the stream against the harness's session files and backfills anything the stream did not carry.

## Alternatives considered

- **Store the harness's native events as they are.** No translation work, but every client would need to understand three vocabularies, and search and filtering would be per harness.
- **Store every delta.** Makes replay identical to live at the token level, at 10 to 100 times the write volume, for no reader benefit.
- **Keep transcripts only in the synced session files and render from them.** The files are in harness-specific formats, encrypted at rest as opaque bundles, and not indexed for reading.

## Consequences

- Live and replay render from the same events, so they cannot differ.
- The session bundle remains the source of truth for resuming; the transcript is the source of truth for reading. Neither is derived from the other at read time.
- Opaque reasoning that a harness does not expose in readable form is not in the transcript.
