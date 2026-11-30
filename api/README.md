# api

Generated and committed descriptions of Gremlet's public surface. Nothing here is written by hand.

- `openapi.json`: the OpenAPI 3.1 document of the REST API, assembled by the operation registry (`crates/gremlet-ops`). The TypeScript client in `packages/api-client` is generated from it.
- `tools.json`: the catalog of the Gremlet toolset, the same operations as MCP tools.

Both files are produced by `just generate`, and CI fails when they are out of date (`just generated-check`). Neither exists yet: they arrive with the operation registry.
