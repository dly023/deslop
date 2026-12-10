//! Stdio JSON-RPC 2.0 MCP server exposing `deslop` verification tools.

mod prompts;
mod schemas;
pub mod tools;

use std::collections::BTreeMap;
use std::io::{self, BufRead, Write};

use core_contract::json::{JsonStyle, Value, parse_json, to_json_string};
use core_runner::pack::LanguagePack;

use crate::prompts::{prompts_get, prompts_list};
use crate::schemas::tool_definitions;
use crate::tools::execute_tool;

const PROTOCOL_DEFAULT: &str = "2024-11-05";
const PROTOCOL_2025: &str = "2025-06-18";
const MAX_MCP_FRAME_BYTES: usize = 4 * 1024 * 1024;

/// Runs the line-delimited JSON-RPC 2.0 server over `reader` and `writer` until EOF.
///
/// # Errors
/// Returns a clear error message if I/O fails unexpectedly.
pub fn run_server<R: BufRead, W: Write>(
    mut reader: R,
    mut writer: W,
    packs: &[&dyn LanguagePack],
    cli_helps: &[(&str, &str)],
) -> Result<(), String> {
    let mut frame_buf = Vec::new();
    let mut oversize = false;

    loop {
        let available = reader
            .fill_buf()
            .map_err(|err| format!("Failed reading MCP stdin frame: {err}."))?;
        if available.is_empty() {
            if oversize {
                let err_line = error_response(
                    Value::Null,
                    -32600,
                    "MCP frame exceeds 4 MiB; split the request or send smaller arguments.",
                );
                if !write_mcp_line(&mut writer, &err_line)? {
                    return Ok(());
                }
            } else if !frame_buf.is_empty()
                && !dispatch_frame(&frame_buf, &mut writer, packs, cli_helps)?
            {
                return Ok(());
            }
            return Ok(());
        }

        let (consume_len, hit_newline) = match available.iter().position(|&b| b == b'\n') {
            Some(nl) => (nl + 1, true),
            None => (available.len(), false),
        };
        let payload_len = if hit_newline {
            consume_len - 1
        } else {
            consume_len
        };

        if !oversize {
            if frame_buf.len().saturating_add(payload_len) > MAX_MCP_FRAME_BYTES {
                oversize = true;
                frame_buf.clear();
            } else {
                frame_buf.extend_from_slice(&available[..payload_len]);
            }
        }
        reader.consume(consume_len);

        if hit_newline {
            if oversize {
                oversize = false;
                frame_buf.clear();
                let err_line = error_response(
                    Value::Null,
                    -32600,
                    "MCP frame exceeds 4 MiB; split the request or send smaller arguments.",
                );
                if !write_mcp_line(&mut writer, &err_line)? {
                    return Ok(());
                }
            } else {
                let keep_going = dispatch_frame(&frame_buf, &mut writer, packs, cli_helps)?;
                frame_buf.clear();
                if !keep_going {
                    return Ok(());
                }
            }
        }
    }
}

/// Runs the line-delimited JSON-RPC 2.0 server over stdin/stdout until EOF.
///
/// # Errors
/// Returns a clear error message if stdin/stdout I/O fails unexpectedly.
pub fn run_stdio_server(
    packs: &[&dyn LanguagePack],
    cli_helps: &[(&str, &str)],
) -> Result<(), String> {
    let stdin = io::stdin();
    let stdout = io::stdout();
    run_server(stdin.lock(), stdout.lock(), packs, cli_helps)
}

fn dispatch_frame<W: Write>(
    raw_bytes: &[u8],
    writer: &mut W,
    packs: &[&dyn LanguagePack],
    cli_helps: &[(&str, &str)],
) -> Result<bool, String> {
    let trimmed_bytes = raw_bytes.strip_suffix(b"\r").unwrap_or(raw_bytes);
    let line = match std::str::from_utf8(trimmed_bytes) {
        Ok(s) => s,
        Err(_) => {
            let err_line = error_response(Value::Null, -32700, "MCP frame is not valid UTF-8.");
            return write_mcp_line(writer, &err_line);
        }
    };
    if line.trim().is_empty() {
        return Ok(true);
    }
    if let Some(reply) = handle_jsonrpc_line(line, packs, cli_helps) {
        return write_mcp_line(writer, &reply);
    }
    Ok(true)
}

fn write_mcp_line<W: Write>(writer: &mut W, line: &str) -> Result<bool, String> {
    if let Err(err) = writeln!(writer, "{line}") {
        if err.kind() == io::ErrorKind::BrokenPipe {
            return Ok(false);
        }
        return Err(format!("Failed writing MCP stdout response: {err}."));
    }
    if let Err(err) = writer.flush() {
        if err.kind() == io::ErrorKind::BrokenPipe {
            return Ok(false);
        }
        return Err(format!("Failed flushing MCP stdout response: {err}."));
    }
    Ok(true)
}

/// Processes one JSON-RPC 2.0 request or notification line, returning `None` for notifications.
#[must_use]
pub fn handle_jsonrpc_line(
    line: &str,
    packs: &[&dyn LanguagePack],
    cli_helps: &[(&str, &str)],
) -> Option<String> {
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
        "initialize" => {
            let client_ver = params
                .and_then(|p| p.get("protocolVersion"))
                .and_then(Value::as_str);
            let negotiated = match client_ver {
                Some(PROTOCOL_2025) => PROTOCOL_2025,
                _ => PROTOCOL_DEFAULT,
            };
            Some(ok_response(req_id, initialize_result(negotiated)))
        }
        "ping" => Some(ok_response(req_id, Value::Object(BTreeMap::new()))),
        "tools/list" => Some(ok_response(req_id, tool_definitions())),
        "prompts/list" => Some(ok_response(req_id, prompts_list())),
        "prompts/get" => {
            let name = params
                .and_then(|p| p.get("name"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let arguments = params
                .and_then(|p| p.get("arguments"))
                .and_then(Value::as_object);
            match prompts_get(name, arguments) {
                Ok(payload) => Some(ok_response(req_id, payload)),
                Err((code, msg)) => Some(error_response(req_id, code, &msg)),
            }
        }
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
            let res = execute_tool(name, arguments, packs, cli_helps);
            let mut body = BTreeMap::new();
            let mut item = BTreeMap::new();
            item.insert("type".to_string(), Value::Str("text".to_string()));
            item.insert("text".to_string(), Value::Str(res.text));
            body.insert(
                "content".to_string(),
                Value::Array(vec![Value::Object(item)]),
            );
            if let Some(structured) = res.structured {
                body.insert("structuredContent".to_string(), structured);
            }
            if res.is_error {
                body.insert("isError".to_string(), Value::Bool(true));
            }
            Some(ok_response(req_id, Value::Object(body)))
        }
        other => Some(error_response(
            req_id,
            -32601,
            &format!(
                "Unknown MCP method '{other}'. Supported: initialize, ping, tools/list, tools/call, prompts/list, prompts/get."
            ),
        )),
    }
}

fn initialize_result(protocol_version: &str) -> Value {
    let mut caps = BTreeMap::new();
    caps.insert("tools".to_string(), Value::Object(BTreeMap::new()));
    caps.insert("prompts".to_string(), Value::Object(BTreeMap::new()));

    let mut info = BTreeMap::new();
    info.insert("name".to_string(), Value::Str("deslop".to_string()));
    info.insert("version".to_string(), Value::Str("0.1.0".to_string()));

    let mut res = BTreeMap::new();
    res.insert(
        "protocolVersion".to_string(),
        Value::Str(protocol_version.to_string()),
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
