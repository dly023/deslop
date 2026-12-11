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
