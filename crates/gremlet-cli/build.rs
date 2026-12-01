use std::{collections::BTreeSet, env, fs, path::PathBuf};

use serde_json::Value;

fn read(file: &str) -> Value {
    let path = format!("../../api/{file}");
    println!("cargo:rerun-if-changed={path}");
    serde_json::from_slice(&fs::read(&path).expect("read committed API catalogue"))
        .expect("valid committed API catalogue")
}

fn main() {
    let tools = read("tools.json");
    let api = read("openapi.json");
    let cli = tools["cli"]
        .as_array()
        .expect("run just generate for the CLI catalogue");
    let mut names = BTreeSet::new();
    for op in cli {
        let name = op["operation"].as_str().expect("operation name");
        let (resource, action) = name.split_once('.').expect("resource.action");
        assert!(
            names.insert((resource.replace('_', "-"), action.replace('_', "-"))),
            "duplicate CLI command for {name}"
        );
        let path = op["path"].as_str().expect("REST path");
        let method = op["method"].as_str().expect("REST method");
        assert!(
            matches!(method, "get" | "post")
                && path.starts_with("/v1/")
                && op["operationId"].is_string()
                && api["paths"][path][method]["operationId"] == op["operationId"],
            "no matching REST operation for {name}"
        );
    }
    for tool in tools["tools"].as_array().expect("MCP tool catalogue") {
        if tool["_meta"]["gremlet/exposure"]
            .as_array()
            .is_some_and(|flags| flags.iter().any(|flag| flag == "cli"))
        {
            let name = tool["_meta"]["gremlet/operation"]
                .as_str()
                .expect("MCP operation name");
            assert!(
                cli.iter().any(|op| op["operation"] == name),
                "missing CLI operation {name}"
            );
        }
    }
    let output = PathBuf::from(env::var_os("OUT_DIR").expect("cargo's output directory"));
    fs::write(
        output.join("cli.json"),
        serde_json::to_vec(cli).expect("serialize CLI catalogue"),
    )
    .expect("write generated CLI catalogue");
}
