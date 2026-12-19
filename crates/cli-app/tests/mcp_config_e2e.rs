//! End-to-end tests for Cursor and Antigravity JSON MCP config registration and status.

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::Value;

static SEQ: AtomicU64 = AtomicU64::new(0);

fn bin_path() -> &'static str {
    env!("CARGO_BIN_EXE_deslop")
}

#[test]
fn cursor_and_antigravity_mcp_install_status_and_uninstall_preserve_siblings() {
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let root: PathBuf =
        std::env::temp_dir().join(format!("deslop-mcp-json-e2e-{}-{seq}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();

    let cursor_cfg = root.join("cursor-mcp.json");
    let ag_cfg = root.join("antigravity-mcp.json");
    fs::write(
        &cursor_cfg,
        r#"{"mcpServers":{"other":{"command":"other-bin","args":[]}},"extraFlag":true}"#,
    )
    .unwrap();

    let dry = Command::new(bin_path())
        .args([
            "mcp",
            "install",
            "--provider",
            "antigravity",
            "--dry-run",
            "--json",
        ])
        .env("DESLOP_CURSOR_MCP_CONFIG", &cursor_cfg)
        .env("DESLOP_ANTIGRAVITY_MCP_CONFIG", &ag_cfg)
        .output()
        .unwrap();
    assert_eq!(dry.status.code(), Some(0));
    assert!(!ag_cfg.exists(), "dry-run must not write config file");

    let status_before = Command::new(bin_path())
        .args(["mcp", "status", "--json"])
        .env("DESLOP_CURSOR_MCP_CONFIG", &cursor_cfg)
        .env("DESLOP_ANTIGRAVITY_MCP_CONFIG", &ag_cfg)
        .output()
        .unwrap();
    assert_eq!(status_before.status.code(), Some(0));
    let before_json: Value = serde_json::from_slice(&status_before.stdout).unwrap();
    let before_providers = before_json["providers"].as_array().unwrap();
    assert!(
        before_providers
            .iter()
            .any(|p| p["provider"] == "cursor" && p["status"] == "not-registered")
    );
    assert!(
        before_providers
            .iter()
            .any(|p| p["provider"] == "antigravity" && p["status"] == "not-registered")
    );

    let install_cursor = Command::new(bin_path())
        .args(["mcp", "install", "--provider", "cursor", "--json"])
        .env("DESLOP_CURSOR_MCP_CONFIG", &cursor_cfg)
        .env("DESLOP_ANTIGRAVITY_MCP_CONFIG", &ag_cfg)
        .output()
        .unwrap();
    assert_eq!(install_cursor.status.code(), Some(0));
    let cursor_val: Value =
        serde_json::from_str(&fs::read_to_string(&cursor_cfg).unwrap()).unwrap();
    assert_eq!(cursor_val["extraFlag"], true);
    assert_eq!(cursor_val["mcpServers"]["other"]["command"], "other-bin");
    assert_eq!(
        cursor_val["mcpServers"]["deslop"]["args"],
        serde_json::json!(["mcp"])
    );

    let install_ag = Command::new(bin_path())
        .args(["mcp", "install", "--provider", "antigravity", "--json"])
        .env("DESLOP_CURSOR_MCP_CONFIG", &cursor_cfg)
        .env("DESLOP_ANTIGRAVITY_MCP_CONFIG", &ag_cfg)
        .output()
        .unwrap();
    assert_eq!(install_ag.status.code(), Some(0));
    assert!(ag_cfg.is_file());

    let status_after = Command::new(bin_path())
        .args(["mcp", "status", "--json"])
        .env("DESLOP_CURSOR_MCP_CONFIG", &cursor_cfg)
        .env("DESLOP_ANTIGRAVITY_MCP_CONFIG", &ag_cfg)
        .output()
        .unwrap();
    assert_eq!(status_after.status.code(), Some(0));
    let after_json: Value = serde_json::from_slice(&status_after.stdout).unwrap();
    let after_providers = after_json["providers"].as_array().unwrap();
    assert!(
        after_providers
            .iter()
            .any(|p| p["provider"] == "cursor" && p["status"] == "registered")
    );
    assert!(
        after_providers
            .iter()
            .any(|p| p["provider"] == "antigravity" && p["status"] == "registered")
    );

    let uninstall_cursor = Command::new(bin_path())
        .args(["mcp", "uninstall", "--provider", "cursor", "--json"])
        .env("DESLOP_CURSOR_MCP_CONFIG", &cursor_cfg)
        .env("DESLOP_ANTIGRAVITY_MCP_CONFIG", &ag_cfg)
        .output()
        .unwrap();
    assert_eq!(uninstall_cursor.status.code(), Some(0));
    let after_rm: Value = serde_json::from_str(&fs::read_to_string(&cursor_cfg).unwrap()).unwrap();
    assert!(after_rm["mcpServers"].get("deslop").is_none());
    assert_eq!(after_rm["mcpServers"]["other"]["command"], "other-bin");

    let _ = fs::remove_dir_all(&root);
}
