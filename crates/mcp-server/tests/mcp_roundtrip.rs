//! Protocol round-trip integration tests for the zero-dep stdio JSON-RPC 2.0 MCP server.

use std::fs;
use std::sync::atomic::{AtomicU64, Ordering};

use core_contract::json::{Value, parse_json};
use mcp_server::handle_jsonrpc_line;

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
    assert_eq!(tools.len(), 8);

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

    let _ = fs::remove_dir_all(&dir);
}
