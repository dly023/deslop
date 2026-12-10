//! Protocol round-trip integration tests for the zero-dep stdio JSON-RPC 2.0 MCP server.

use std::fs;
use std::io::Cursor;
use std::sync::atomic::{AtomicU64, Ordering};

use core_contract::json::{Value, parse_json};
use mcp_server::{handle_jsonrpc_line, run_server};

static MCP_SEQ: AtomicU64 = AtomicU64::new(0);

#[test]
fn mcp_initialize_tools_list_check_review_and_unknown_method() {
    let helps = &[("root", "usage help text")];

    let init_raw = handle_jsonrpc_line(
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#,
        helps,
    )
    .unwrap();
    let init_val = parse_json(&init_raw).unwrap();
    assert_eq!(
        init_val
            .as_object()
            .unwrap()
            .get("result")
            .and_then(Value::as_object)
            .and_then(|r| r.get("protocolVersion"))
            .and_then(Value::as_str),
        Some("2024-11-05")
    );

    assert!(
        handle_jsonrpc_line(
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
            helps
        )
        .is_none()
    );

    let list_raw =
        handle_jsonrpc_line(r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#, helps).unwrap();
    let list_val = parse_json(&list_raw).unwrap();
    let tools = list_val
        .as_object()
        .unwrap()
        .get("result")
        .and_then(Value::as_object)
        .and_then(|r| r.get("tools"))
        .and_then(Value::as_array)
        .unwrap();
    assert_eq!(tools.len(), 9);
    assert!(!tools.iter().any(|t| {
        t.as_object()
            .and_then(|m| m.get("name"))
            .and_then(Value::as_str)
            == Some("deslop_waive")
    }));
    let first_tool = tools[0].as_object().unwrap();
    assert!(first_tool.contains_key("outputSchema"));
    assert!(first_tool.contains_key("annotations"));

    let init_2025 = handle_jsonrpc_line(
        r#"{"jsonrpc":"2.0","id":10,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#,
        helps,
    )
    .unwrap();
    assert!(init_2025.contains("2025-06-18"));

    let prompts_raw = handle_jsonrpc_line(
        r#"{"jsonrpc":"2.0","id":11,"method":"prompts/list"}"#,
        helps,
    )
    .unwrap();
    let prompts_val = parse_json(&prompts_raw).unwrap();
    let prompts = prompts_val
        .as_object()
        .unwrap()
        .get("result")
        .and_then(Value::as_object)
        .and_then(|r| r.get("prompts"))
        .and_then(Value::as_array)
        .unwrap();
    assert_eq!(prompts.len(), 5);

    let prompt_get_raw = handle_jsonrpc_line(
        r#"{"jsonrpc":"2.0","id":12,"method":"prompts/get","params":{"name":"rust_metacognition","arguments":{"target":"E0382"}}}"#,
        helps,
    )
    .unwrap();
    assert!(prompt_get_raw.contains("E0382"));
    assert!(prompt_get_raw.contains("Domain"));

    let seq = MCP_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("deslop-mcp-{}-{seq}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(dir.join("Cargo.toml"), "[package]\nname = \"demo\"\n").unwrap();
    fs::write(
        dir.join("src/main.rs"),
        "fn main() { let _ = Some(1).unwrap(); }\n",
    )
    .unwrap();

    let call_bad = format!(
        r#"{{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{{"name":"deslop_check","arguments":{{"cwd":"{}"}}}}}}"#,
        dir.display()
    );
    let bad_raw = handle_jsonrpc_line(&call_bad, helps).unwrap();
    let bad_val = parse_json(&bad_raw).unwrap();
    let bad_res = bad_val
        .as_object()
        .unwrap()
        .get("result")
        .and_then(Value::as_object)
        .unwrap();
    assert!(matches!(bad_res.get("isError"), Some(Value::Bool(true))));

    fs::write(
        dir.join("src/main.rs"),
        "fn main() { let _ = Some(1).unwrap_or(0); }\n",
    )
    .unwrap();
    let good_raw = handle_jsonrpc_line(&call_bad, helps).unwrap();
    let good_val = parse_json(&good_raw).unwrap();
    let good_res = good_val
        .as_object()
        .unwrap()
        .get("result")
        .and_then(Value::as_object)
        .unwrap();
    assert!(good_res.get("isError").is_none());

    let review_raw = handle_jsonrpc_line(
        r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"deslop_review_copy","arguments":{}}}"#,
        helps,
    )
    .unwrap();
    assert!(review_raw.contains("RUST_PROD_UNWRAP"));
    assert!(review_raw.contains("usage help text"));

    let unknown_raw =
        handle_jsonrpc_line(r#"{"jsonrpc":"2.0","id":5,"method":"bogus/method"}"#, helps).unwrap();
    assert!(unknown_raw.contains("-32601"));

    let bad_lang = handle_jsonrpc_line(
        &format!(
            r#"{{"jsonrpc":"2.0","id":6,"method":"tools/call","params":{{"name":"deslop_check","arguments":{{"cwd":"{}","lang":"python"}}}}}}"#,
            dir.display()
        ),
        helps,
    )
    .unwrap();
    let bad_lang_val = parse_json(&bad_lang).unwrap();
    let bad_lang_res = bad_lang_val
        .as_object()
        .unwrap()
        .get("result")
        .and_then(Value::as_object)
        .unwrap();
    assert!(matches!(
        bad_lang_res.get("isError"),
        Some(Value::Bool(true))
    ));

    let half_diff = handle_jsonrpc_line(
        &format!(
            r#"{{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{{"name":"deslop_inspect","arguments":{{"cwd":"{}","base":"a.json"}}}}}}"#,
            dir.display()
        ),
        helps,
    )
    .unwrap();
    let half_diff_val = parse_json(&half_diff).unwrap();
    let half_diff_res = half_diff_val
        .as_object()
        .unwrap()
        .get("result")
        .and_then(Value::as_object)
        .unwrap();
    assert!(matches!(
        half_diff_res.get("isError"),
        Some(Value::Bool(true))
    ));
    assert!(half_diff.contains("Both `base` and `head`"));

    fs::write(
        dir.join("Cargo.lock"),
        "version = 3\n\n[[package]]\nname = \"native-tls\"\nversion = \"0.2.12\"\n",
    )
    .unwrap();
    let deps_raw = handle_jsonrpc_line(
        &format!(
            r#"{{"jsonrpc":"2.0","id":8,"method":"tools/call","params":{{"name":"deslop_deps","arguments":{{"cwd":"{}"}}}}}}"#,
            dir.display()
        ),
        helps,
    )
    .unwrap();
    assert!(deps_raw.contains("native_tls_crates"));
    assert!(deps_raw.contains("native-tls"));
    assert!(deps_raw.contains("git_crates"));
    assert!(deps_raw.contains("structuredContent"));

    let summary_raw = handle_jsonrpc_line(
        &format!(
            r#"{{"jsonrpc":"2.0","id":13,"method":"tools/call","params":{{"name":"deslop_check","arguments":{{"cwd":"{}","summary_only":true}}}}}}"#,
            dir.display()
        ),
        helps,
    )
    .unwrap();
    assert!(summary_raw.contains("structuredContent"));
    assert!(summary_raw.contains("Summary:"));

    let selftest_raw = handle_jsonrpc_line(
        r#"{"jsonrpc":"2.0","id":14,"method":"tools/call","params":{"name":"deslop_selftest","arguments":{}}}"#,
        helps,
    )
    .unwrap();
    assert!(selftest_raw.contains("PASS"));
    assert!(selftest_raw.contains("structuredContent"));

    let ctx_raw = handle_jsonrpc_line(
        &format!(
            r#"{{"jsonrpc":"2.0","id":15,"method":"tools/call","params":{{"name":"deslop_crate_context","arguments":{{"cwd":"{}"}}}}}}"#,
            dir.display()
        ),
        helps,
    )
    .unwrap();
    assert!(ctx_raw.contains("Project Crate Context"));
    assert!(ctx_raw.contains("structuredContent"));

    fs::write(
        dir.join("src/lib.rs"),
        "//! Demo crate docs.\npub fn demo_api(x: i32) -> i32 { x + 1 }\n",
    )
    .unwrap();
    let api_raw = handle_jsonrpc_line(
        &format!(
            r#"{{"jsonrpc":"2.0","id":16,"method":"tools/call","params":{{"name":"deslop_crate_context","arguments":{{"cwd":"{}","crate_name":"demo"}}}}}}"#,
            dir.display()
        ),
        helps,
    )
    .unwrap();
    assert!(api_raw.contains("pub fn demo_api"));

    let waive_refused = handle_jsonrpc_line(
        r#"{"jsonrpc":"2.0","id":17,"method":"tools/call","params":{"name":"deslop_waive","arguments":{"rule":"RUST_PROD_UNWRAP","reason":"testing refusal"}}}"#,
        helps,
    )
    .unwrap();
    assert!(waive_refused.contains("human-only"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn mcp_run_server_rejects_oversize_frame_and_recovers_for_next_request() {
    let helps = &[("root", "usage help text")];
    let mut input = vec![b'x'; 4 * 1024 * 1024 + 64];
    input.push(b'\n');
    input.extend_from_slice(br#"{"jsonrpc":"2.0","id":99,"method":"ping"}"#);
    input.push(b'\n');

    let mut output = Vec::new();
    run_server(Cursor::new(input), &mut output, helps).unwrap();

    let text = String::from_utf8(output).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 2, "expected 2 response lines, got: {lines:?}");
    assert!(lines[0].contains("-32600"), "got: {}", lines[0]);
    assert!(lines[0].contains("4 MiB"), "got: {}", lines[0]);
    let ok = parse_json(lines[1]).unwrap();
    assert!(ok.as_object().unwrap().contains_key("result"));
}
