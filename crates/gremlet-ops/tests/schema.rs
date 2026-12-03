//! The generated documents are contracts with models as well as with programs:
//! every operation, schema, property, and enum value carries a description
//! (architecture section 9.1), and every tool is a valid MCP tool definition.

use gremlet_ops::{Registry, credentials, schema};
use serde_json::Value;

fn check_described(path: &str, schema: &Value, problems: &mut Vec<String>) {
    let Some(object) = schema.as_object() else {
        return;
    };
    if let Some(properties) = object.get("properties").and_then(Value::as_object) {
        for (name, property) in properties {
            if property
                .get("description")
                .and_then(Value::as_str)
                .is_none_or(str::is_empty)
            {
                problems.push(format!("{path}.{name} has no description"));
            }
            check_described(&format!("{path}.{name}"), property, problems);
        }
    }
    for keyword in ["oneOf", "anyOf"] {
        for (index, variant) in object
            .get(keyword)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .enumerate()
        {
            if variant.get("const").is_some() && variant.get("description").is_none() {
                problems.push(format!("{path}.{keyword}[{index}] has no description"));
            }
            check_described(&format!("{path}.{keyword}[{index}]"), variant, problems);
        }
    }
    if let Some(items) = object.get("items") {
        check_described(&format!("{path}[]"), items, problems);
    }
}

#[test]
fn every_definition_and_schema_is_described() {
    let registry = Registry::standard();
    let mut problems = Vec::new();
    for def in registry.definitions() {
        if def.summary.is_empty() || def.summary.ends_with('.') {
            problems.push(format!(
                "{}: the summary is one line without a final period",
                def.name
            ));
        }
        if def.description.len() < 20 {
            problems.push(format!(
                "{}: the description is missing or too short",
                def.name
            ));
        }
        let parts: Vec<&str> = def.name.split('.').collect();
        if parts.len() != 2
            || parts.iter().any(|part| {
                part.is_empty() || !part.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
            })
        {
            problems.push(format!("{}: the name is noun.verb in lowercase", def.name));
        }
        if !serde_json::from_str::<Value>(def.example).is_ok_and(|v| v.is_object()) {
            problems.push(format!("{}: the example is a JSON object", def.name));
        }
    }

    let openapi = schema::openapi(&registry);
    for (name, component) in openapi["components"]["schemas"]
        .as_object()
        .expect("schemas")
    {
        if component
            .get("description")
            .and_then(Value::as_str)
            .is_none_or(str::is_empty)
        {
            problems.push(format!("schema {name} has no description"));
        }
        check_described(name, component, &mut problems);
    }
    for (path, methods) in openapi["paths"].as_object().expect("paths") {
        for (method, operation) in methods.as_object().expect("methods") {
            for parameter in operation["parameters"].as_array().expect("parameters") {
                if parameter.get("$ref").is_none()
                    && parameter["description"].as_str().is_none_or(str::is_empty)
                {
                    problems.push(format!(
                        "{method} {path}: parameter {} has no description",
                        parameter["name"]
                    ));
                }
            }
        }
    }
    assert!(problems.is_empty(), "undescribed:\n{}", problems.join("\n"));
}

#[test]
fn every_cli_exposure_has_exactly_one_rest_command_including_person_only_operations() {
    let registry = Registry::standard();
    let catalog = schema::tools(&registry);
    let openapi = schema::openapi(&registry);
    let cli = catalog["cli"].as_array().expect("CLI catalogue");
    let expected: Vec<_> = registry
        .definitions()
        .filter(|def| def.exposure.cli)
        .collect();
    assert_eq!(cli.len(), expected.len());
    for def in expected {
        let operation = cli
            .iter()
            .find(|entry| entry["operation"] == def.name)
            .expect(def.name);
        assert_eq!(operation["path"], def.http.path);
        assert_eq!(operation["method"], def.http.method.as_str());
        assert_eq!(
            openapi["paths"][def.http.path][def.http.method.as_str()]["operationId"],
            operation["operationId"]
        );
    }
    assert!(
        cli.iter()
            .any(|entry| entry["operation"] == "deliverable.review")
    );
    assert!(
        !catalog["tools"]
            .as_array()
            .expect("MCP catalogue")
            .iter()
            .any(|tool| tool["_meta"]["gremlet/operation"] == "deliverable.review")
    );
}

/// CMD-2, US-27.1: every operation a person or a script can call has exactly one command, and
/// no two operations share one. The requirement covers every operation with a person-facing
/// surface: the API, and the tools a person's own session calls. Two kinds fall outside it by
/// its own wording, and that is the reading of the requirement rather than a list of exceptions,
/// which is why this case names no operation and asserts the rule over whatever the registry
/// holds. The `mcp_injected` operations are the tools an agent gets inside its own run, not
/// operations a person or a script calls. An operation with no surface at all is one the
/// platform itself calls, such as the stored call an approval runs.
#[test]
fn cmd_2_every_operation_a_person_can_call_has_exactly_one_command() {
    let registry = Registry::standard();
    let catalog = schema::tools(&registry);
    let cli = catalog["cli"].as_array().expect("CLI catalogue");
    let mut commands: Vec<String> = Vec::new();
    let mut expected = 0;
    for def in registry.definitions() {
        if !(def.exposure.api || def.exposure.mcp_remote) {
            assert!(
                !cli.iter().any(|entry| entry["operation"] == def.name),
                "{} is called from inside a run or by the platform, so it needs no command",
                def.name
            );
            continue;
        }
        expected += 1;
        let entry = cli
            .iter()
            .find(|entry| entry["operation"] == def.name)
            .unwrap_or_else(|| panic!("{} is callable by a person but has no command", def.name));
        assert_eq!(entry["path"], def.http.path, "{}", def.name);
        assert_eq!(entry["method"], def.http.method.as_str(), "{}", def.name);
        commands.push(
            entry["operationId"]
                .as_str()
                .expect("a command name")
                .to_owned(),
        );
    }
    assert_eq!(
        cli.len(),
        expected,
        "the catalogue holds a command for something else"
    );
    let mut unique = commands.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(
        unique.len(),
        commands.len(),
        "two operations share a command name"
    );
}

#[test]
fn every_tool_is_an_mcp_tool() {
    let registry = Registry::standard();
    let tools = schema::tools(&registry);
    let tools = tools["tools"].as_array().expect("tools");
    assert_eq!(
        tools.len(),
        registry
            .definitions()
            .filter(|def| def.exposure.mcp())
            .count()
    );
    for tool in tools {
        let name = tool["name"].as_str().expect("name");
        assert!(
            name.bytes().all(|b| b.is_ascii_lowercase() || b == b'_'),
            "{name}"
        );
        assert_eq!(
            tool["inputSchema"]["type"], "object",
            "{name} takes an object"
        );
        assert_eq!(
            tool["outputSchema"]["type"], "object",
            "{name} returns an object"
        );
        assert!(
            !tool.to_string().contains("$ref"),
            "{name} is self-contained"
        );
        assert!(tool["description"].as_str().is_some_and(|d| !d.is_empty()));
    }
}

#[test]
fn routes_are_unique() {
    let registry = Registry::standard();
    let mut routes: Vec<(&str, &str)> = registry
        .definitions()
        .map(|def| (def.http.method.as_str(), def.http.path))
        .collect();
    let count = routes.len();
    routes.sort_unstable();
    routes.dedup();
    assert_eq!(
        routes.len(),
        count,
        "no two operations share a method and path"
    );
}

#[test]
fn every_scope_the_api_description_names_is_a_scope() {
    let openapi = schema::openapi(&Registry::standard());
    let mut named = Vec::new();
    for schema in openapi["components"]["schemas"]
        .as_object()
        .expect("schemas")
        .values()
    {
        if let Some(text) = schema["properties"]["scopes"]["description"].as_str() {
            named.extend(text.split('`').skip(1).step_by(2).map(str::to_owned));
        }
    }
    for path in openapi["paths"].as_object().expect("paths").values() {
        for operation in path.as_object().expect("operations").values() {
            let example = &operation["requestBody"]["content"]["application/json"]["example"];
            if let Some(scopes) = example["scopes"].as_array() {
                named.extend(
                    scopes
                        .iter()
                        .map(|scope| scope.as_str().expect("a scope").to_owned()),
                );
            }
        }
    }
    assert!(named.len() >= 4, "{named:?}");
    for name in named {
        assert!(credentials::scope(&name).is_some(), "{name} is not a scope");
    }
}
