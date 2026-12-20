//! "Able to fail" verification proof for all 4 cross-language `WIRE_*` rules driven by `WirePack::rule_probes()`.

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use core_contract::config::load_repo_config;
use core_contract::types::Finding;
use core_runner::pack::{LanguagePack, ScanContext};
use core_scanner::walker::discover_files;
use pack_wire::WirePack;
use pack_wire::rules_catalog::WIRE_RULES;

static WIRE_SEQ: AtomicU64 = AtomicU64::new(0);

fn scan_wire_fixture(files: &[(&str, &str)]) -> Result<Vec<Finding>, String> {
    let seq = WIRE_SEQ.fetch_add(1, Ordering::Relaxed);
    let root: PathBuf =
        std::env::temp_dir().join(format!("deslop-wire-atf-{}-{seq}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    for (rel, body) in files {
        let full = root.join(rel);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        fs::write(&full, body).map_err(|e| e.to_string())?;
    }
    let cfg = load_repo_config(&root)?;
    let discovered = discover_files(&root, &cfg);
    let pack = WirePack;
    let ctx = ScanContext {
        root: &root,
        files: &discovered,
        all_files: &discovered,
        config: &cfg,
    };
    let findings = pack.scan_static(&ctx).findings;
    let _ = fs::remove_dir_all(&root);
    Ok(findings)
}

#[test]
fn all_4_wire_rules_prove_able_to_fail_and_pass_clean() {
    let probes = WirePack.rule_probes();
    let tested_ids: BTreeSet<&str> = probes.iter().map(|p| p.rule_id).collect();
    let catalog_ids: BTreeSet<&str> = WIRE_RULES.iter().map(|r| r.id).collect();
    assert_eq!(tested_ids, catalog_ids);

    for probe in probes {
        let bad = scan_wire_fixture(probe.bad_files).unwrap();
        assert!(
            bad.iter().any(|f| f.rule_id == probe.rule_id),
            "Rule {} failed on broken wire fixture: {bad:?}",
            probe.rule_id
        );

        let good = scan_wire_fixture(probe.good_files).unwrap();
        assert!(
            !good.iter().any(|f| f.rule_id == probe.rule_id),
            "Rule {} false-fired on clean wire fixture: {good:?}",
            probe.rule_id
        );
    }
}

#[test]
fn wire_catches_go_raw_api_calls_outside_ui_directory() {
    let hits = scan_wire_fixture(&[
        ("deslop.toml", "wire_client_dirs = [\"internal/rpc\"]\n"),
        (
            "desktop/client_view.go",
            "package desktop\nimport \"net/http\"\nfunc Load() { _, _ = http.Get(\"/api/v1/tasks\") }\n",
        ),
        (
            "internal/rpc/client.go",
            "package rpc\nimport \"net/http\"\nfunc Load() { _, _ = http.Get(\"/api/v1/tasks\") }\n",
        ),
    ])
    .unwrap();
    assert_eq!(hits.len(), 1, "hits: {hits:?}");
    assert_eq!(hits[0].rule_id, "WIRE_RAW_RPC_CALL");
    assert_eq!(hits[0].file, "desktop/client_view.go");
}

#[test]
fn wire_honors_custom_api_prefixes_and_codec_globs() {
    let rpc_hits = scan_wire_fixture(&[
        (
            "deslop.toml",
            "[wire]\nclient_dirs = [\"src/rpc\"]\napi_prefixes = [\"/rpc/\"]\ncodec_globs = [\"src/codec/**\"]\n",
        ),
        (
            "src/view.ts",
            "export const go = () => fetch(\"/rpc/orders\");\n",
        ),
        (
            "src/rpc/api.ts",
            "export const ok = () => fetch(\"/rpc/orders\");\n",
        ),
        (
            "src/codec/decode.rs",
            "fn f(v: &serde_json::Value) {\n    let _ = v.get(\"a\").and_then(|x| x.as_str());\n    let _ = v.get(\"b\").and_then(|x| x.as_str());\n    let _ = v.get(\"c\").and_then(|x| x.as_str());\n}\n",
        ),
        (
            "src/app/parse.rs",
            "fn f(v: &serde_json::Value) {\n    let _ = v.get(\"a\").and_then(|x| x.as_str());\n    let _ = v.get(\"b\").and_then(|x| x.as_str());\n    let _ = v.get(\"c\").and_then(|x| x.as_str());\n}\n",
        ),
    ])
    .unwrap();
    assert!(
        rpc_hits.iter().any(|f| f.rule_id == "WIRE_RAW_RPC_CALL"
            && f.file == "src/view.ts"
            && f.what.contains("/rpc/")),
        "expected custom /rpc/ hit, got: {rpc_hits:?}"
    );
    assert!(
        !rpc_hits
            .iter()
            .any(|f| f.rule_id == "WIRE_RAW_RPC_CALL" && f.file == "src/rpc/api.ts"),
        "unexpected allowed-dir hit: {rpc_hits:?}"
    );
    assert!(
        !rpc_hits
            .iter()
            .any(|f| f.rule_id == "WIRE_STRINGLY_JSON_SCRAPE" && f.file == "src/codec/decode.rs"),
        "codec glob should exempt src/codec/decode.rs: {rpc_hits:?}"
    );
    assert!(
        rpc_hits
            .iter()
            .any(|f| f.rule_id == "WIRE_STRINGLY_JSON_SCRAPE" && f.file == "src/app/parse.rs"),
        "expected scrape hit in src/app/parse.rs: {rpc_hits:?}"
    );
}
