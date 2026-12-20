//! "Able to fail" verification proof for all 9 TypeScript static D0 rules driven by `TypeScriptPack::rule_probes()`.

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use core_contract::config::load_repo_config;
use core_contract::types::Finding;
use core_runner::pack::{LanguagePack, ScanContext};
use core_scanner::walker::discover_files;
use pack_ts::TypeScriptPack;
use pack_ts::rules_catalog::TS_RULES;

static TS_SEQ: AtomicU64 = AtomicU64::new(0);

fn scan_ts_fixture(files: &[(&str, &str)]) -> Result<Vec<Finding>, String> {
    let seq = TS_SEQ.fetch_add(1, Ordering::Relaxed);
    let root: PathBuf =
        std::env::temp_dir().join(format!("deslop-ts-atf-{}-{seq}", std::process::id()));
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
    let pack = TypeScriptPack;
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
fn all_9_ts_rules_prove_able_to_fail_and_pass_clean() {
    let probes = TypeScriptPack.rule_probes();
    let tested_ids: BTreeSet<&str> = probes.iter().map(|p| p.rule_id).collect();
    let catalog_ids: BTreeSet<&str> = TS_RULES.iter().map(|r| r.id).collect();
    assert_eq!(tested_ids, catalog_ids);

    for probe in probes {
        let bad = scan_ts_fixture(probe.bad_files).unwrap();
        assert!(
            bad.iter().any(|f| f.rule_id == probe.rule_id),
            "Rule {} failed on broken TS fixture",
            probe.rule_id
        );

        let good = scan_ts_fixture(probe.good_files).unwrap();
        assert!(
            !good.iter().any(|f| f.rule_id == probe.rule_id),
            "Rule {} false-fired on clean TS fixture\nFindings: {good:?}",
            probe.rule_id
        );
    }
}
