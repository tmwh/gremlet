//! The documents generated from the registry: `api/openapi.json` (OpenAPI 3.1) and
//! `api/tools.json` (the MCP tool catalog). Both use JSON Schema 2020-12 from the
//! same Rust types, so the REST API and the toolset cannot drift (MCP-6).

use schemars::SchemaGenerator;
use schemars::generate::SchemaSettings;
use serde_json::{Map, Value, json};

use crate::auth::{
    AcceptInvitationInput, InvitationPreview, InvitationTokenInput, SessionInfo, SetupInput,
    SetupStatus, SignInInput, SignedIn,
};
use crate::feed::{
    StreamChange, StreamDelta, StreamHeartbeat, StreamReady, StreamReset, StreamTranscript,
};
use crate::operation::{Effect, HttpMethod};
use crate::registry::Registry;

/// The header that names the organization a request is made in.
pub const ORGANIZATION_HEADER: &str = "Gremlet-Organization";

/// The cookie that holds the web app's session token (architecture section 10.1).
pub const SESSION_COOKIE: &str = "__Host-gremlet_session";

/// The header every cookie-authenticated write must carry as `Gremlet-Client: web`.
/// A cross-site form cannot set it.
pub const CLIENT_HEADER: &str = "Gremlet-Client";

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
    let session_paths = session_paths(&mut generator);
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
            "security": [{ "session": [] }, { "cookie": [] }],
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

    for (path, item) in session_paths {
        paths.insert(path, item);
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
                    "description": "A session token from `POST /v1/sessions` with client `cli` or `native`, or a personal access token.",
                },
                "cookie": {
                    "type": "apiKey",
                    "in": "cookie",
                    "name": SESSION_COOKIE,
                    "description": format!("The web app's session, set by `POST /v1/sessions` with client `web`. Every POST, PUT, PATCH, and DELETE authenticated by the cookie must send `{CLIENT_HEADER}: web`, and its `Origin`, when present, must be the instance's own; otherwise it is refused with 403."),
                },
            },
        },
    })
}

/// The MCP tools and the separate CLI projection of the operation catalogue.
pub fn tools(registry: &Registry) -> Value {
    let mut generator = SchemaSettings::draft2020_12()
        .with(|settings| {
            settings.inline_subschemas = true;
            settings.meta_schema = None;
        })
        .into_generator();
    let mut tools = Vec::new();
    let mut cli = Vec::new();
    for def in registry
        .definitions()
        .filter(|def| def.exposure.mcp() || def.exposure.cli)
    {
        let (input, output) = registry
            .schemas(def.name, &mut generator)
            .expect("a definition the registry listed has schemas");
        if def.exposure.cli {
            assert!(
                def.exposure.api,
                "{} needs a REST route for the CLI",
                def.name
            );
            cli.push(json!({
                "operation": def.name,
                "operationId": def.tool_name(),
                "method": def.http.method.as_str(),
                "path": def.http.path,
                "summary": def.summary,
                "description": def.description,
                "inputSchema": input,
            }));
        }
        if !def.exposure.mcp() {
            continue;
        }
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
    json!({ "version": API_VERSION, "tools": tools, "cli": cli })
}

/// The routes outside the registry: first-run setup, sessions, and the stream.
/// They run before an organization is chosen, or hold a connection open, so they
/// are not operations; their bodies are the same Rust types the server uses.
fn session_paths(generator: &mut SchemaGenerator) -> Vec<(String, Value)> {
    let setup_status = generator.subschema_for::<SetupStatus>().to_value();
    let setup_input = generator.subschema_for::<SetupInput>().to_value();
    let sign_in_input = generator.subschema_for::<SignInInput>().to_value();
    let invitation_token = generator.subschema_for::<InvitationTokenInput>().to_value();
    let invitation_preview = generator.subschema_for::<InvitationPreview>().to_value();
    let accept_invitation = generator
        .subschema_for::<AcceptInvitationInput>()
        .to_value();
    let signed_in = generator.subschema_for::<SignedIn>().to_value();
    let session_info = generator.subschema_for::<SessionInfo>().to_value();
    let ready = generator.subschema_for::<StreamReady>().to_value();
    let change = generator.subschema_for::<StreamChange>().to_value();
    let reset = generator.subschema_for::<StreamReset>().to_value();
    let heartbeat = generator.subschema_for::<StreamHeartbeat>().to_value();
    let transcript = generator.subschema_for::<StreamTranscript>().to_value();
    let delta = generator.subschema_for::<StreamDelta>().to_value();
    let problem = json!({ "$ref": "#/components/responses/Problem" });
    let json_body = |schema: &Value| json!({ "application/json": { "schema": schema } });
    let signed_in_response = json!({
        "description": format!("Signed in. A `web` client gets the session in the `{SESSION_COOKIE}` cookie and `token: null`; `cli` and `native` get the bearer token in `token`, once."),
        "headers": {
            "Set-Cookie": {
                "description": format!("For `web` only: `{SESSION_COOKIE}=<token>; Path=/; HttpOnly; Secure; SameSite=Lax; Max-Age=<seconds>`."),
                "schema": { "type": "string" },
            },
        },
        "content": json_body(&signed_in),
    });
    let web_client = json!({
        "name": CLIENT_HEADER,
        "in": "header",
        "required": false,
        "description": "Required as `web` when the client is `web` or the request is authenticated by the cookie.",
        "schema": { "type": "string", "enum": ["web"] },
    });
    let both = json!([{ "session": [] }, { "cookie": [] }]);
    vec![
        (
            "/v1/setup".to_owned(),
            json!({
                "get": {
                    "operationId": "setup_get",
                    "summary": "Check whether the instance needs first-run setup",
                    "description": "Returns whether the instance still waits for its first administrator. Needs no session.",
                    "tags": ["session"],
                    "security": [],
                    "parameters": [],
                    "responses": {
                        "200": { "description": "The setup status.", "content": json_body(&setup_status) },
                        "default": problem,
                    },
                },
                "post": {
                    "operationId": "setup_complete",
                    "summary": "Create the first administrator",
                    "description": "Creates the first administrator, their organization (with them as its owner), and a session, with the one-time setup code the server logs at startup while no user exists (INS-2). Fails with 409 `conflict` once any user exists, 403 `forbidden` for a wrong code, and 429 `rate_limited` after repeated wrong codes.",
                    "tags": ["session"],
                    "security": [],
                    "parameters": [web_client],
                    "requestBody": { "required": true, "content": json_body(&setup_input) },
                    "responses": { "201": signed_in_response, "default": problem },
                },
            }),
        ),
        (
            "/v1/sessions".to_owned(),
            json!({
                "post": {
                    "operationId": "session_create",
                    "summary": "Sign in with an email and a password",
                    "description": "Signs a person in and creates a session: 14 days for `web`, 90 days for `cli` and `native`. A wrong email and a wrong password both fail with the same 401. Repeated failures for one account or from one address fail with 429 `rate_limited` and a `Retry-After` header.",
                    "tags": ["session"],
                    "security": [],
                    "parameters": [web_client],
                    "requestBody": { "required": true, "content": json_body(&sign_in_input) },
                    "responses": { "201": signed_in_response, "default": problem },
                },
            }),
        ),
        (
            "/v1/invitations/preview".to_owned(),
            json!({
                "post": {
                    "operationId": "invitation_preview",
                    "summary": "See what an invitation link offers",
                    "description": "Returns the organization, the role, the email the invitation is bound to if any, who invited, and when the link expires. Needs no session. An unknown, used, revoked, or expired link fails with 404, all with the same message. The token is in the body so that it stays out of logs of URLs.",
                    "tags": ["session"],
                    "security": [],
                    "parameters": [],
                    "requestBody": { "required": true, "content": json_body(&invitation_token) },
                    "responses": {
                        "200": { "description": "What the invitation offers.", "content": json_body(&invitation_preview) },
                        "default": problem,
                    },
                },
            }),
        ),
        (
            "/v1/invitations/accept".to_owned(),
            json!({
                "post": {
                    "operationId": "invitation_accept",
                    "summary": "Accept an invitation",
                    "description": "Joins the invitation's organization with its role and signs in, as `POST /v1/sessions` does. A new email gets a new account with the name and password given. An email that already has an account joins with it only when the password is that account's (401 otherwise); nobody is signed in by an email alone. An invitation bound to an email takes only that address, typed by the person; another address fails with 404, as a used, revoked, expired, or unknown link does. A person already in the organization gets 409. The link works once. Repeated failures on a link or from an address fail with 429 `rate_limited`.",
                    "tags": ["session"],
                    "security": [],
                    "parameters": [web_client],
                    "requestBody": { "required": true, "content": json_body(&accept_invitation) },
                    "responses": { "201": signed_in_response, "default": problem },
                },
            }),
        ),
        (
            "/v1/session".to_owned(),
            json!({
                "get": {
                    "operationId": "session_get",
                    "summary": "Get the current session",
                    "description": "Returns the session the request is authenticated by, its person, and the organizations they belong to. Use an organization's `id` as the `Gremlet-Organization` header of other calls.",
                    "tags": ["session"],
                    "security": both,
                    "parameters": [],
                    "responses": {
                        "200": { "description": "The current session.", "content": json_body(&session_info) },
                        "default": problem,
                    },
                },
                "delete": {
                    "operationId": "session_delete",
                    "summary": "Sign out",
                    "description": "Revokes the session the request is authenticated by; the next request with it fails with 401. Clears the cookie for the web app.",
                    "tags": ["session"],
                    "security": both,
                    "parameters": [web_client],
                    "responses": {
                        "204": { "description": "Signed out." },
                        "default": problem,
                    },
                },
            }),
        ),
        (
            "/v1/stream".to_owned(),
            json!({
                "get": {
                    "operationId": "stream_open",
                    "summary": "Stream the organization's changes and issues' transcripts",
                    "description": "Server-Sent Events (architecture section 11.5). The topic `org` is the organization's change feed: every entity a committed operation created, updated, or deleted, in transaction order, never skipped. The topic `issue:<id>` is that issue's transcript: every durable event in order, never skipped and never repeated, then the text of items still being produced. Events: `ready` first, with each topic's cursor; `change` for each entity change (only the last change of a transaction carries an `id`); `transcript` for each durable event of an issue; `snapshot` once per item still being produced, after an issue's replay, with its text so far; `delta` for the next text of such an item, without an `id`; `heartbeat` every 15 seconds; `reset` when the requested `org` cursor cannot be continued from, after which the client refetches through REST and keeps reading. An event's `id` holds the cursor of every topic of the stream, so resuming with the `Last-Event-ID` header, which browsers send on reconnect, or with the `cursors` parameter continues each topic where it stopped. Without a cursor, `org` starts at the current head and an issue topic at its first event. An issue the member may not see is not found. The stream ends when the session is revoked or an issue can no longer be read. Every event's `data` is one JSON object: see `x-gremlet-events`.",
                    "tags": ["stream"],
                    "security": both,
                    "parameters": [
                        {
                            "name": "organization",
                            "in": "query",
                            "required": false,
                            "description": format!("The organization to stream, as its identifier. Required unless the {ORGANIZATION_HEADER} header names it; a browser's EventSource cannot set headers."),
                            "schema": { "$ref": "#/components/schemas/OrganizationId" },
                        },
                        {
                            "name": "topics",
                            "in": "query",
                            "required": false,
                            "description": "The topics to stream, comma-separated: `org`, and `issue:<id>` for each issue whose transcript to stream, at most 20. Defaults to `org`.",
                            "schema": { "type": "string", "default": "org" },
                        },
                        {
                            "name": "cursors",
                            "in": "query",
                            "required": false,
                            "description": "Where to resume each topic, comma-separated, such as `org:9123,issue:iss_…:41`: an event `id` the client received.",
                            "schema": { "type": "string" },
                        },
                        {
                            "name": "Last-Event-ID",
                            "in": "header",
                            "required": false,
                            "description": "The last event `id` the client received; takes precedence over `cursors`.",
                            "schema": { "type": "string" },
                        },
                        {
                            "name": ORGANIZATION_HEADER,
                            "in": "header",
                            "required": false,
                            "description": "The organization to stream, when the `organization` parameter is not given.",
                            "schema": { "$ref": "#/components/schemas/OrganizationId" },
                        },
                    ],
                    "responses": {
                        "200": {
                            "description": "An event stream. Responses set `Cache-Control: no-store` and `X-Accel-Buffering: no`.",
                            "content": { "text/event-stream": { "schema": { "type": "string" } } },
                        },
                        "default": problem,
                    },
                    "x-gremlet-events": {
                        "ready": ready,
                        "change": change,
                        "heartbeat": heartbeat,
                        "reset": reset,
                        "transcript": transcript,
                        "snapshot": delta,
                        "delta": delta,
                    },
                },
            }),
        ),
    ]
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
                "enum": ["invalid_input", "unauthenticated", "forbidden", "session_required", "not_found", "conflict", "rate_limited", "try_again", "outcome_unknown", "internal"],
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
