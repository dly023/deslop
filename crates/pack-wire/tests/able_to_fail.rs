//! "Able to fail" verification proof for all 4 cross-language `WIRE_*` rules.

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use core_contract::types::{Finding, RepoConfig};
use core_runner::pack::{LanguagePack, ScanContext};
use core_scanner::walker::discover_files;
use pack_wire::WirePack;
use pack_wire::rules_catalog::WIRE_RULES;

static WIRE_SEQ: AtomicU64 = AtomicU64::new(0);

fn scan_wire_fixture(files: &[(&str, &str)], cfg: RepoConfig) -> Result<Vec<Finding>, String> {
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
    let discovered = discover_files(&root, &cfg);
    let pack = WirePack;
    let ctx = ScanContext {
        root: &root,
        files: &discovered,
        config: &cfg,
    };
    let findings = pack.scan_static(&ctx).findings;
    let _ = fs::remove_dir_all(&root);
    Ok(findings)
}

#[test]
fn all_4_wire_rules_prove_able_to_fail_and_pass_clean() {
    let cfg = RepoConfig {
        wire_dto_types: vec!["SessionEvent".to_string()],
        wire_client_dirs: vec!["web/api".to_string()],
        ..RepoConfig::default()
    };

    let bad = scan_wire_fixture(
        &[
            (
                "backend/src/handler.rs",
                concat!(
                    "fn handle(ev: SessionEvent, v: &Value) {\n",
                    "  let SessionEvent { id, .. } = ev;\n",
                    "  let _a = v.get(\"a\").and_then(|x| x.as_str());\n",
                    "  let _b = v.get(\"b\").and_then(|x| x.as_str());\n",
                    "  let _c = v.get(\"c\").and_then(|x| x.as_str());\n",
                    "  emit_event(\"turn_started\");\n",
                    "}\n",
                ),
            ),
            (
                "web/ui/panel.ts",
                concat!(
                    "fetch(\"/api/turns\");\n",
                    "source.addEventListener(\"turn_finished\", () => {});\n",
                ),
            ),
        ],
        cfg.clone(),
    )
    .unwrap();

    let bad_rules: BTreeSet<&str> = bad.iter().map(|f| f.rule_id.as_str()).collect();
    let expected: BTreeSet<&str> = WIRE_RULES.iter().map(|r| r.id).collect();
    assert_eq!(bad_rules, expected, "got findings: {bad:?}");

    let good = scan_wire_fixture(
        &[
            (
                "backend/src/handler.rs",
                concat!(
                    "fn handle(ev: SessionEvent, req: TypedReq) {\n",
                    "  let SessionEvent { id, seq } = ev;\n",
                    "  emit_event(\"turn_finished\");\n",
                    "}\n",
                ),
            ),
            (
                "web/api/client.ts",
                "export function getTurns() { return fetch(\"/api/turns\"); }\n",
            ),
            (
                "web/ui/panel.ts",
                concat!(
                    "source.addEventListener(\"turn_finished\", () => {});\n",
                    "window.addEventListener(\"keydown\", () => {});\n",
                ),
            ),
        ],
        cfg,
    )
    .unwrap();
    assert!(good.is_empty(), "expected clean wire scan, got: {good:?}");
}
