//! Able-to-fail fixture tests verifying all `CORE_*` rules fail on broken inputs and pass on clean code.

use std::collections::BTreeSet;
use std::fs;
use std::sync::atomic::{AtomicU64, Ordering};

use core_contract::types::{FileScope, Lang, RepoConfig};
use core_scanner::rules::{CORE_RULES, CoreScanOutput, scan_core};
use core_scanner::walker::new_scanned_file;

static TEST_SEQ: AtomicU64 = AtomicU64::new(0);

fn scan_single_file(
    rel: &str,
    body: &str,
    lang: Lang,
    max_lines: usize,
) -> Result<CoreScanOutput, String> {
    let id = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("deslop-core-int-{}-{id}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let full = dir.join(rel);
    if let Some(parent) = full.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    fs::write(&full, body).map_err(|e| e.to_string())?;
    let file = new_scanned_file(rel.to_string(), full, lang, FileScope::Production);
    let cfg = RepoConfig {
        max_prod_file_lines: max_lines,
        ..RepoConfig::default()
    };
    let out = scan_core(&dir, &[file], &cfg);
    let _ = fs::remove_dir_all(&dir);
    Ok(out)
}

fn scan_single_rust(rel: &str, body: &str, max_lines: usize) -> Result<CoreScanOutput, String> {
    scan_single_file(rel, body, Lang::Rust, max_lines)
}

#[test]
fn core_rules_fail_on_bad_code_and_pass_on_good_code() {
    let secret_bad = format!("const K: &str = \"{}{}\";", "ghp_", "abcdefghijklmnop");
    let bad = scan_single_rust(
        "src/lib.rs",
        &format!(
            "{secret_bad}\nfn f() {{ let _ = std::fs::write(\"secret.json\", b\"x\"); let _ = Err(\"error\"); }}\n"
        ),
        1,
    )
    .unwrap();
    let rules: BTreeSet<&str> = bad.findings.iter().map(|f| f.rule_id.as_str()).collect();
    assert!(rules.contains("CORE_HARDCODED_SECRET"));
    assert!(rules.contains("CORE_LARGE_FILE"));
    assert!(rules.contains("CORE_NON_ATOMIC_SECRET_WRITE"));
    assert!(rules.contains("CORE_CRYPTIC_ERROR_COPY"));

    let good = scan_single_rust(
        "src/lib.rs",
        "fn ok() -> Result<(), String> { Err(\"Failed reading config file '/etc/app.toml': permission denied.\".into()) }\n",
        50,
    )
    .unwrap();
    assert!(
        good.findings.is_empty(),
        "expected clean scan, got {:?}",
        good.findings
    );
}

#[test]
fn core_trivial_waiver_rejects_placeholder_and_honors_valid() {
    let bad = scan_single_rust(
        "src/lib.rs",
        "// deslop:allow RUST_PROD_UNWRAP reason=\"fix\"\nfn f() {}\n",
        50,
    )
    .unwrap();
    assert!(
        bad.findings
            .iter()
            .any(|f| f.rule_id == "CORE_TRIVIAL_WAIVER")
    );
    assert!(bad.inline_waivers.is_empty());

    let good = scan_single_rust(
        "src/lib.rs",
        "// deslop:allow RUST_PROD_UNWRAP reason=\"Static compile-time constant guarantees valid regex\"\nfn f() {}\n",
        50,
    )
    .unwrap();
    assert!(good.findings.is_empty());
    assert_eq!(good.inline_waivers.len(), 1);
}

#[test]
fn core_rules_catalog_has_self_explanatory_copy() {
    for spec in CORE_RULES {
        assert!(spec.summary.len() >= 16, "short summary for {}", spec.id);
        assert!(spec.why.len() >= 16, "short why for {}", spec.id);
        assert!(spec.fix.len() >= 16, "short fix for {}", spec.id);
    }
}

#[test]
fn core_large_file_ignores_agnostic_non_source_files() {
    let long_readme = "documentation line\n".repeat(600);
    let out = scan_single_file("README.md", &long_readme, Lang::Agnostic, 500).unwrap();
    assert!(
        !out.findings.iter().any(|f| f.rule_id == "CORE_LARGE_FILE"),
        "expected no CORE_LARGE_FILE on README.md, got {:?}",
        out.findings
    );
}
