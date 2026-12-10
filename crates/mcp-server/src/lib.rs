//! Zero-dependency stdio JSON-RPC 2.0 MCP server exposing `deslop` verification tools.

mod schemas;
pub mod tools;

use std::collections::BTreeMap;
use std::io::{self, BufRead, Write};

use core_contract::json::{JsonStyle, Value, parse_json, to_json_string};

use crate::schemas::tool_definitions;
use crate::tools::execute_tool;

const PROTOCOL_VERSION: &str = "2024-11-05";

/// Runs the line-delimited JSON-RPC 2.0 server over stdin/stdout until EOF.
///
/// # Errors
/// Returns a clear error message if stdin/stdout I/O fails unexpectedly.
pub fn run_stdio_server(cli_helps: &[(&str, &str)]) -> Result<(), String> {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut out = stdout.lock();

    for line_res in stdin.lock().lines() {
        let line = line_res.map_err(|err| format!("Failed reading MCP stdin line: {err}."))?;
        if line.trim().is_empty() {
            continue;
        }
        if let Some(reply) = handle_jsonrpc_line(&line, cli_helps) {
            if let Err(err) = writeln!(out, "{reply}") {
                if err.kind() == io::ErrorKind::BrokenPipe {
                    return Ok(());
                }
                return Err(format!("Failed writing MCP stdout response: {err}."));
            }
            if let Err(err) = out.flush() {
                if err.kind() == io::ErrorKind::BrokenPipe {
                    return Ok(());
                }
                return Err(format!("Failed flushing MCP stdout response: {err}."));
            }
        }
    }
    Ok(())
}

/// Processes one JSON-RPC 2.0 request or notification line, returning `None` for notifications.
#[must_use]
pub fn handle_jsonrpc_line(line: &str, cli_helps: &[(&str, &str)]) -> Option<String> {
    let parsed = match parse_json(line) {
        Ok(v) => v,
        Err(err) => {
            return Some(error_response(
                Value::Null,
                -32700,
                &format!("Invalid JSON-RPC payload: {err}"),
            ));
        }
    };
    let Some(req) = parsed.as_object() else {
        return Some(error_response(
            Value::Null,
            -32600,
            "JSON-RPC request must be an object. Expected e.g. {\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/list\"}.",
        ));
    };

    let id = req.get("id").cloned();
    let Some(method) = req.get("method").and_then(Value::as_str) else {
        return id.map(|req_id| {
            error_response(
                req_id,
                -32600,
                "JSON-RPC request is missing string 'method'. Expected e.g. {\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/list\"}.",
            )
        });
    };

    let params = req.get("params").and_then(Value::as_object);
    let req_id = id?;

    match method {
        "initialize" => Some(ok_response(req_id, initialize_result())),
        "ping" => Some(ok_response(req_id, Value::Object(BTreeMap::new()))),
        "tools/list" => Some(ok_response(req_id, tool_definitions())),
        "tools/call" => {
            let name = params
                .and_then(|p| p.get("name"))
                .and_then(Value::as_str)
                .unwrap_or("");
            if name.is_empty() {
                return Some(error_response(
                    req_id,
                    -32602,
                    "Missing tool 'name' inside tools/call params. Expected e.g. {\"name\":\"deslop_check\",\"arguments\":{}}.",
                ));
            }
            let arguments = params
                .and_then(|p| p.get("arguments"))
                .and_then(Value::as_object);
            let res = execute_tool(name, arguments, cli_helps);
            let mut body = BTreeMap::new();
            let mut item = BTreeMap::new();
            item.insert("type".to_string(), Value::Str("text".to_string()));
            item.insert("text".to_string(), Value::Str(res.text));
            body.insert(
                "content".to_string(),
                Value::Array(vec![Value::Object(item)]),
            );
            if res.is_error {
                body.insert("isError".to_string(), Value::Bool(true));
            }
            Some(ok_response(req_id, Value::Object(body)))
        }
        other => Some(error_response(
            req_id,
            -32601,
            &format!(
                "Unknown MCP method '{other}'. Supported: initialize, ping, tools/list, tools/call."
            ),
        )),
    }
}

fn initialize_result() -> Value {
    let mut caps = BTreeMap::new();
    caps.insert("tools".to_string(), Value::Object(BTreeMap::new()));

    let mut info = BTreeMap::new();
    info.insert("name".to_string(), Value::Str("deslop".to_string()));
    info.insert("version".to_string(), Value::Str("0.1.0".to_string()));

    let mut res = BTreeMap::new();
    res.insert(
        "protocolVersion".to_string(),
        Value::Str(PROTOCOL_VERSION.to_string()),
    );
    res.insert("capabilities".to_string(), Value::Object(caps));
    res.insert("serverInfo".to_string(), Value::Object(info));
    Value::Object(res)
}

fn ok_response(id: Value, result: Value) -> String {
    let mut root = BTreeMap::new();
    root.insert("jsonrpc".to_string(), Value::Str("2.0".to_string()));
    root.insert("id".to_string(), id);
    root.insert("result".to_string(), result);
    to_json_string(&Value::Object(root), JsonStyle::Compact)
}

fn error_response(id: Value, code: i64, message: &str) -> String {
    let mut err = BTreeMap::new();
    err.insert("code".to_string(), Value::Int(code));
    err.insert("message".to_string(), Value::Str(message.to_string()));

    let mut root = BTreeMap::new();
    root.insert("jsonrpc".to_string(), Value::Str("2.0".to_string()));
    root.insert("id".to_string(), id);
    root.insert("error".to_string(), Value::Object(err));
    to_json_string(&Value::Object(root), JsonStyle::Compact)
}
