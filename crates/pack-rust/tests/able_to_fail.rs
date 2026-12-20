//! "Able to fail" verification proof for all 36 Rust static D0 rules.
//! Every rule MUST fail on its broken fixture AND stay silent on its clean counterpart.

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use core_contract::config::load_repo_config;
use core_contract::types::{Finding, RepoConfig};
use core_runner::pack::{LanguagePack, ScanContext};
use core_scanner::walker::discover_files;
use pack_rust::RustPack;
use pack_rust::rules_catalog::RUST_RULES;

static FIXTURE_SEQ: AtomicU64 = AtomicU64::new(0);

fn scan_fixture(files: &[(&str, &str)]) -> Result<Vec<Finding>, String> {
    let seq = FIXTURE_SEQ.fetch_add(1, Ordering::Relaxed);
    let root: PathBuf =
        std::env::temp_dir().join(format!("deslop-rust-atf-{}-{seq}", std::process::id()));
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
    let pack = RustPack;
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
fn all_36_rust_rules_prove_able_to_fail_and_pass_clean() {
    let probes = RustPack.rule_probes();
    let tested_ids: BTreeSet<&str> = probes.iter().map(|p| p.rule_id).collect();
    let catalog_ids: BTreeSet<&str> = RUST_RULES.iter().map(|r| r.id).collect();
    assert_eq!(
        tested_ids, catalog_ids,
        "Every rule in RUST_RULES must have a RuleProbe"
    );

    for probe in probes {
        let bad_hits = scan_fixture(probe.bad_files).unwrap();
        assert!(
            bad_hits.iter().any(|f| f.rule_id == probe.rule_id),
            "Rule {} failed to fire on broken fixture",
            probe.rule_id
        );

        let good_hits = scan_fixture(probe.good_files).unwrap();
        assert!(
            !good_hits.iter().any(|f| f.rule_id == probe.rule_id),
            "Rule {} false-fired on clean fixture\nFindings: {good_hits:?}",
            probe.rule_id
        );
    }
}

#[test]
fn nested_test_attribute_inside_cfg_test_does_not_trigger_prod_unwrap() {
    let src = "#[cfg(test)]\nmod tests {\n    #[test]\n    fn a() {}\n    fn helper() { None::<i32>.unwrap(); }\n}\n";
    let hits = scan_fixture(&[("src/lib.rs", src)]).unwrap();
    assert!(
        !hits.iter().any(|f| f.rule_id == "RUST_PROD_UNWRAP"),
        "unexpected RUST_PROD_UNWRAP inside #[cfg(test)]: {hits:?}"
    );
}

#[test]
fn blocking_in_async_catches_imported_std_fs_and_allows_tokio_fs() {
    let bad = "use std::fs;\nasync fn f() { let _ = fs::read_to_string(\"a\"); }\n";
    let bad_hits = scan_fixture(&[("src/lib.rs", bad)]).unwrap();
    assert!(
        bad_hits
            .iter()
            .any(|f| f.rule_id == "RUST_BLOCKING_IN_ASYNC"),
        "expected RUST_BLOCKING_IN_ASYNC for imported std::fs: {bad_hits:?}"
    );

    let good = "use tokio::fs;\nasync fn f() { let _ = tokio::fs::read_to_string(\"a\"); }\n";
    let good_hits = scan_fixture(&[("src/lib.rs", good)]).unwrap();
    assert!(
        !good_hits
            .iter()
            .any(|f| f.rule_id == "RUST_BLOCKING_IN_ASYNC"),
        "unexpected RUST_BLOCKING_IN_ASYNC for tokio::fs: {good_hits:?}"
    );
}

#[test]
fn sqlite_deferred_tx_ignores_non_rusqlite_transaction_methods() {
    let clean = "fn f(db: &OtherDb) { let _tx = db.transaction(); }\n";
    let clean_hits = scan_fixture(&[("src/lib.rs", clean)]).unwrap();
    assert!(
        !clean_hits
            .iter()
            .any(|f| f.rule_id == "RUST_SQLITE_DEFERRED_TX"),
        "unexpected RUST_SQLITE_DEFERRED_TX on non-rusqlite .transaction(): {clean_hits:?}"
    );

    let bad =
        "use rusqlite::Connection;\nfn f(conn: &Connection) { let _tx = conn.transaction(); }\n";
    let bad_hits = scan_fixture(&[("src/lib.rs", bad)]).unwrap();
    assert!(
        bad_hits
            .iter()
            .any(|f| f.rule_id == "RUST_SQLITE_DEFERRED_TX"),
        "expected RUST_SQLITE_DEFERRED_TX on rusqlite .transaction(): {bad_hits:?}"
    );
}

#[test]
fn single_pass_scan_counts_production_assumptions_and_skips_test_regions() {
    let dir = std::env::temp_dir().join(format!("deslop-assump-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(
        dir.join("src/lib.rs"),
        r#"#[allow(dead_code, reason = "fixture keeps unused helper for layout tests")]
fn helper() {}
pub fn raw(p: *const u8) -> u8 {
    // SAFETY: caller guarantees p is valid for reads.
    unsafe { *p }
}
#[cfg(test)]
mod tests {
    #[allow(dead_code)]
    fn t() { unsafe {} }
}
"#,
    )
    .unwrap();

    let cfg = RepoConfig::default();
    let discovered = discover_files(&dir, &cfg);
    let ctx = ScanContext {
        root: &dir,
        files: &discovered,
        all_files: &discovered,
        config: &cfg,
    };
    let scan = RustPack.scan_static(&ctx);
    let _ = fs::remove_dir_all(&dir);

    assert_eq!(scan.assumptions.allow_attributes, 1);
    assert_eq!(scan.assumptions.unsafe_blocks, 1);
    assert_eq!(scan.assumptions.ffi_externs, 0);
    assert_eq!(scan.assumptions.inline_asm, 0);
}

#[test]
fn uncached_regex_allows_lazy_helpers_and_local_caches_while_catching_direct_calls() {
    let clean = r#"
use std::sync::{LazyLock, Mutex};
static LIST: LazyLock<Vec<Regex>> = LazyLock::new(|| compile_all(&["a"]));
fn compile_one(pat: &str) -> Option<Regex> {
    Regex::new(pat).ok()
}
fn compile_all(pats: &[&str]) -> Vec<Regex> {
    pats.iter().filter_map(compile_one).collect()
}
fn with_local_cache(pat: &str) -> Option<Regex> {
    static CACHE: LazyLock<Mutex<Vec<Regex>>> = LazyLock::new(|| Mutex::new(Vec::new()));
    let _g = CACHE.lock();
    Regex::new(pat).ok()
}
#[cfg(test)]
mod tests {
    use super::compile_one;
    #[test]
    fn unit_calls_helper() {
        let _ = compile_one("a");
    }
}
"#;
    let clean_hits = scan_fixture(&[("src/lib.rs", clean)]).unwrap();
    assert!(
        !clean_hits
            .iter()
            .any(|f| f.rule_id == "RUST_UNCACHED_REGEX"),
        "unexpected RUST_UNCACHED_REGEX false positive: {clean_hits:?}"
    );

    let bad = r#"
fn helper(pat: &str) -> Option<Regex> { Regex::new(pat).ok() }
pub fn handle(pat: &str) -> Option<Regex> { helper(pat) }
"#;
    let bad_hits = scan_fixture(&[("src/lib.rs", bad)]).unwrap();
    assert!(
        bad_hits.iter().any(|f| f.rule_id == "RUST_UNCACHED_REGEX"),
        "expected RUST_UNCACHED_REGEX on non-lazy helper: {bad_hits:?}"
    );

    let unrelated_lazy_bad = r#"
use std::sync::{LazyLock, Mutex};
fn compile_each(pat: &str) -> Option<Regex> {
    static OTHER: LazyLock<Mutex<Vec<String>>> = LazyLock::new(|| Mutex::new(Vec::new()));
    let _g = OTHER.lock();
    Regex::new(pat).ok()
}
"#;
    let unrelated_hits = scan_fixture(&[("src/lib.rs", unrelated_lazy_bad)]).unwrap();
    assert!(
        unrelated_hits
            .iter()
            .any(|f| f.rule_id == "RUST_UNCACHED_REGEX"),
        "expected RUST_UNCACHED_REGEX when local LazyLock is unrelated to Regex: {unrelated_hits:?}"
    );
}
