# api

Generated and committed descriptions of Gremlet's public surface. Nothing here is written by hand: `just generate` writes both files from the operation registry in `crates/gremlet-ops`, and CI fails when they are out of date (`just generated-check`). Every change to the public surface is therefore visible in review (architecture section 9.6).

## openapi.json

The OpenAPI 3.1 document of the REST API (JSON Schema 2020-12). One path per operation exposed on the API, with `operationId` equal to the tool name. Every request carries a bearer token and the `Gremlet-Organization` header; errors are RFC 9457 problem documents with a stable `code`. The TypeScript client in `packages/api-client` is generated from it.

## tools.json

The catalog of the Gremlet toolset: the same operations as MCP tools. The CLI's client commands are generated from this file at build time (architecture sections 9.1 and 12.5), so its shape is a contract and changes only additively:

```text
{
  "version": "<the API version>",
  "tools": [                       sorted by operation name
    {
      "name": "issue_create",       the operation name with "_" for "."
      "title": "...",               one line
      "description": "...",
      "inputSchema": {...},         JSON Schema 2020-12, type object, self-contained (no $ref)
      "outputSchema": {...},        JSON Schema 2020-12, type object, self-contained
      "annotations": {              MCP tool annotations
        "readOnlyHint": bool, "destructiveHint": bool, "idempotentHint": bool, "openWorldHint": bool
      },
      "_meta": {
        "gremlet/operation": "issue.create",
        "gremlet/capability": "issues",
        "gremlet/exposure": ["api", "mcp_remote", "mcp_injected", "cli"]
      }
    }
  ]
}
```

Each entry other than `_meta` is a valid MCP `Tool`. A client generator reads `gremlet/operation` for the resource and action (`gremlet issue create`), `gremlet/exposure` to skip operations not exposed on the CLI, and the input schema's properties, `required` list, and descriptions for flags and help.
