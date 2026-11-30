//! Stub of the injected stdio MCP server (docs/architecture.md section 9.3) with two tools,
//! issue_comment and wait_timer, that log their calls. Newline-delimited JSON-RPC on stdio.
//!
//! Usage: spike-shim --log <file>. `spike-shim context-hook ...` is the tool hook of S10
//! (spike_core::context::hook_main).
//!
//! Usage of the server: spike-shim --log <file>. Every request is appended to the log with the time and the
//! shim's parent process id, which identifies the harness process that started it.

use std::io::{BufRead, Write};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(|a| a == "context-hook").unwrap_or(false) {
        std::process::exit(spike_core::context::hook_main(&args[2..]));
    }
    let log_path = args.iter().position(|a| a == "--log").and_then(|i| args.get(i + 1)).cloned();
    let mut log = log_path.and_then(|p| std::fs::OpenOptions::new().create(true).append(true).open(p).ok());
    let ppid = unsafe { libc::getppid() };
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let Ok(msg) = serde_json::from_str::<Value>(&line) else { continue };
        let method = msg["method"].as_str().unwrap_or("").to_string();
        if let Some(f) = log.as_mut() {
            let t = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
            let _ = writeln!(f, "{}", json!({"t_ms": t as u64, "ppid": ppid, "method": method, "params": msg.get("params")}));
        }
        let Some(id) = msg.get("id").cloned() else { continue };
        let result = match method.as_str() {
            "initialize" => json!({
                "protocolVersion": msg["params"]["protocolVersion"].as_str().unwrap_or("2025-06-18"),
                "capabilities": {"tools": {"listChanged": false}},
                "serverInfo": {"name": "gremlet", "version": "0.0.0-spike"}
            }),
            "ping" => json!({}),
            "tools/list" => json!({"tools": [
                {
                    "name": "issue_comment",
                    "description": "Post a comment on the current issue.",
                    "inputSchema": {"type": "object", "properties": {"body": {"type": "string", "description": "Comment text"}}, "required": ["body"]}
                },
                {
                    "name": "wait_timer",
                    "description": "End the run and wake again after the given number of seconds.",
                    "inputSchema": {"type": "object", "properties": {"seconds": {"type": "integer", "minimum": 1}}, "required": ["seconds"]}
                }
            ]}),
            "tools/call" => {
                let name = msg["params"]["name"].as_str().unwrap_or("");
                let text = match name {
                    "issue_comment" => "Comment posted.".to_string(),
                    "wait_timer" => format!("Timer set for {} seconds.", msg["params"]["arguments"]["seconds"]),
                    other => {
                        reply(&mut stdout, json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32602, "message": format!("unknown tool {other}")}}));
                        continue;
                    }
                };
                json!({"content": [{"type": "text", "text": text}], "isError": false})
            }
            "resources/list" => json!({"resources": []}),
            "prompts/list" => json!({"prompts": []}),
            _ => {
                reply(&mut stdout, json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": "method not found"}}));
                continue;
            }
        };
        reply(&mut stdout, json!({"jsonrpc": "2.0", "id": id, "result": result}));
    }
}

fn reply(out: &mut std::io::Stdout, v: Value) {
    let _ = writeln!(out, "{v}");
    let _ = out.flush();
}
