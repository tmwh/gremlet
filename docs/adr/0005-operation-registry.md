# ADR-0005: One operation registry generates REST, OpenAPI, MCP tools, and the CLI

- Status: Proposed (approved together with the architecture document)
- Date: 2026-11-30
- Architecture: section 9

## Context

MCP-6 requires the toolset to be "generated from the same schema as the public API, so they never drift". MCP-4 requires one permission model and one audit trail for the interface, the API, and the toolset. CLI-0 requires that everything the web app does is possible through the API, and MCP-8 that the CLI mirrors the toolset.

## Decision

Every action is an `Operation`: a Rust type with input and output types that derive `serde` and `schemars`, a definition (name, HTTP binding, capability, effect, exposure), an `authorize` function, and an `execute` function. A registry is the only way to call one; it validates, authorizes, executes in a transaction, and writes the audit and change-feed rows. axum routes, the OpenAPI 3.1 document, the MCP tool catalog, and the CLI commands are generated from the registry. The generated `api/openapi.json` and `api/tools.json` are committed and checked in CI. MCP protocol handling uses the official `rmcp` SDK.

## Alternatives considered

- **Write REST handlers and MCP tools separately against shared services.** They drift, and authorization and audit get reimplemented per surface.
- **OpenAPI first, generate Rust from it.** Code generation for Rust servers is weak, and the document cannot express authorization, gating, or exposure.
- **Generate MCP tools from the OpenAPI document at runtime.** Possible, but descriptions and shapes tuned for HTTP are poor tool definitions; the registry lets both be written once with both readers in mind.
- **utoipa for OpenAPI.** A good generator with its own schema model; using it would make MCP's JSON Schema a second source.

## Consequences

- Adding an operation adds it to every surface, to the cross-tenant test suite, and to the audit trail, with no extra code.
- OpenAPI 3.1 is required (it is the version that uses JSON Schema 2020-12 as is).
- Descriptions are mandatory and linted, because models read them.
