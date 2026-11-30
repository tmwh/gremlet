//! The documents generated from the registry: `api/openapi.json` (OpenAPI 3.1) and
//! `api/tools.json` (the MCP tool catalog). Both use JSON Schema 2020-12 from the
//! same Rust types, so the REST API and the toolset cannot drift (MCP-6).

use schemars::generate::SchemaSettings;
use serde_json::{Map, Value, json};

use crate::operation::{Effect, HttpMethod};
use crate::registry::Registry;

/// The header that names the organization a request is made in.
pub const ORGANIZATION_HEADER: &str = "Gremlet-Organization";

const API_VERSION: &str = env!("CARGO_PKG_VERSION");

/// The OpenAPI 3.1 document of every operation exposed on the REST API.
pub fn openapi(registry: &Registry) -> Value {
    let mut generator = SchemaSettings::draft2020_12()
        .with(|settings| settings.definitions_path = "/components/schemas".into())
        .into_generator();
    let mut bound = Vec::new();
    for def in registry.definitions().filter(|def| def.exposure.api) {
        let (input, output) = registry
            .schemas(def.name, &mut generator)
            .expect("a definition the registry listed has schemas");
        bound.push((def, input, output));
    }
    let mut schemas = generator.take_definitions(true);

    let mut paths = Map::new();
    for (def, input, output) in bound {
        let input_object = resolve(&schemas, input.as_value());
        let properties = input_object
            .get("properties")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let required: Vec<&str> = input_object
            .get("required")
            .and_then(Value::as_array)
            .map(|names| names.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        let path_parameters: Vec<&str> = def.http.path_parameters().collect();
        let property = |name: &str| properties.get(name).cloned().unwrap_or_else(|| json!({}));
        let description =
            |schema: &Value| schema.get("description").cloned().unwrap_or(Value::Null);

        let mut parameters = vec![json!({ "$ref": "#/components/parameters/Organization" })];
        for name in &path_parameters {
            let schema = property(name);
            parameters.push(json!({
                "name": name,
                "in": "path",
                "required": true,
                "description": description(&schema),
                "schema": schema,
            }));
        }
        let example: Value =
            serde_json::from_str(def.example).expect("an operation's example is JSON");
        let mut operation = json!({
            "operationId": def.tool_name(),
            "summary": def.summary,
            "description": def.description,
            "tags": [def.name.split('.').next().unwrap_or(def.name)],
            "security": [{ "session": [] }],
            "x-gremlet-capability": def.capability.as_str(),
            "x-gremlet-effect": match def.effect { Effect::Read => "read", Effect::Write => "write" },
            "responses": {
                def.http.status.to_string(): {
                    "description": def.summary,
                    "content": { "application/json": { "schema": output } },
                },
                "default": { "$ref": "#/components/responses/Problem" },
            },
        });
        match def.http.method {
            HttpMethod::Get => {
                for (name, schema) in properties
                    .iter()
                    .filter(|(name, _)| !path_parameters.contains(&name.as_str()))
                {
                    let mut parameter = json!({
                        "name": name,
                        "in": "query",
                        "required": required.contains(&name.as_str()),
                        "description": description(schema),
                        "schema": schema,
                    });
                    if let Some(value) = example.get(name) {
                        parameter["example"] = value.clone();
                    }
                    parameters.push(parameter);
                }
            }
            HttpMethod::Post => {
                let body = if path_parameters.is_empty() {
                    input.to_value()
                } else {
                    let mut body = input_object.clone();
                    for name in &path_parameters {
                        if let Some(properties) =
                            body.get_mut("properties").and_then(Value::as_object_mut)
                        {
                            properties.remove(*name);
                        }
                        if let Some(required) =
                            body.get_mut("required").and_then(Value::as_array_mut)
                        {
                            required.retain(|value| value != name);
                        }
                    }
                    body
                };
                operation["requestBody"] = json!({
                    "required": true,
                    "content": { "application/json": { "schema": body, "example": example } },
                });
            }
        }
        operation["parameters"] = Value::Array(parameters);
        let path = paths.entry(def.http.path).or_insert_with(|| json!({}));
        path[def.http.method.as_str()] = operation;
    }

    schemas.insert("Problem".into(), problem_schema());
    json!({
        "openapi": "3.1.1",
        "info": {
            "title": "Gremlet API",
            "version": API_VERSION,
            "description": "The REST API of a Gremlet platform. Generated from the operation registry; do not edit.",
            "license": { "name": "MIT", "identifier": "MIT" },
        },
        "jsonSchemaDialect": "https://json-schema.org/draft/2020-12/schema",
        "paths": paths,
        "components": {
            "schemas": schemas,
            "parameters": {
                "Organization": {
                    "name": ORGANIZATION_HEADER,
                    "in": "header",
                    "required": true,
                    "description": "The organization the request is made in, as its identifier.",
                    "schema": { "$ref": "#/components/schemas/OrganizationId" },
                },
            },
            "responses": {
                "Problem": {
                    "description": "An error, as an RFC 9457 problem document.",
                    "content": { "application/problem+json": { "schema": { "$ref": "#/components/schemas/Problem" } } },
                },
            },
            "securitySchemes": {
                "session": {
                    "type": "http",
                    "scheme": "bearer",
                    "description": "A session token or a personal access token.",
                },
            },
        },
    })
}

/// The MCP tool catalog: every operation exposed on an MCP surface.
pub fn tools(registry: &Registry) -> Value {
    let mut generator = SchemaSettings::draft2020_12()
        .with(|settings| {
            settings.inline_subschemas = true;
            settings.meta_schema = None;
        })
        .into_generator();
    let mut tools = Vec::new();
    for def in registry.definitions().filter(|def| def.exposure.mcp()) {
        let (input, output) = registry
            .schemas(def.name, &mut generator)
            .expect("a definition the registry listed has schemas");
        let read_only = def.effect == Effect::Read;
        tools.push(json!({
            "name": def.tool_name(),
            "title": def.summary,
            "description": def.description,
            "inputSchema": input,
            "outputSchema": output,
            "annotations": {
                "readOnlyHint": read_only,
                "destructiveHint": false,
                "idempotentHint": read_only,
                "openWorldHint": false,
            },
            "_meta": {
                "gremlet/operation": def.name,
                "gremlet/capability": def.capability.as_str(),
                "gremlet/exposure": def.exposure.surfaces(),
            },
        }));
    }
    json!({ "version": API_VERSION, "tools": tools })
}

/// Follows a `$ref` into the collected definitions.
fn resolve<'a>(schemas: &'a Map<String, Value>, schema: &'a Value) -> &'a Value {
    schema
        .get("$ref")
        .and_then(Value::as_str)
        .and_then(|reference| reference.strip_prefix("#/components/schemas/"))
        .and_then(|name| schemas.get(name))
        .unwrap_or(schema)
}

fn problem_schema() -> Value {
    json!({
        "type": "object",
        "description": "An RFC 9457 problem document with a stable error code.",
        "required": ["type", "title", "status", "code"],
        "properties": {
            "type": { "type": "string", "description": "A URI reference that identifies the problem type." },
            "title": { "type": "string", "description": "A short summary of the problem type." },
            "status": { "type": "integer", "description": "The HTTP status code." },
            "detail": { "type": "string", "description": "An explanation specific to this occurrence." },
            "code": {
                "type": "string",
                "description": "The stable error code.",
                "enum": ["invalid_input", "unauthenticated", "forbidden", "not_found", "internal"],
            },
        },
    })
}

/// The documents exactly as they are committed: pretty JSON with a final newline.
pub fn render(document: &Value) -> String {
    let mut text = serde_json::to_string_pretty(document).expect("a JSON value serializes");
    text.push('\n');
    text
}
