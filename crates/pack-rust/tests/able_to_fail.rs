//! "Able to fail" verification proof for all 36 Rust static D0 rules.
//! Every rule MUST fail on its broken fixture AND stay silent on its clean counterpart.

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use core_contract::types::{Finding, RepoConfig};
use core_runner::pack::{LanguagePack, ScanContext};
use core_scanner::walker::discover_files;
use pack_rust::RustPack;
use pack_rust::rules_catalog::RUST_RULES;

static FIXTURE_SEQ: AtomicU64 = AtomicU64::new(0);

struct RuleCase {
    rule_id: &'static str,
    rel_file: &'static str,
    extra_file: Option<(&'static str, &'static str)>,
    bad_src: &'static str,
    good_src: &'static str,
}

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
    let cfg = RepoConfig::default();
    let discovered = discover_files(&root, &cfg);
    let pack = RustPack;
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
fn all_36_rust_rules_prove_able_to_fail_and_pass_clean() {
    let cases: &[RuleCase] = &[
        RuleCase {
            rule_id: "RUST_PROD_UNWRAP",
            rel_file: "src/main.rs",
            extra_file: None,
            bad_src: "fn f(x: Option<i32>) -> i32 { x.unwrap() }",
            good_src: "fn f(x: Option<i32>) -> i32 { x.unwrap_or(0) }",
        },
        RuleCase {
            rule_id: "RUST_PROD_PANIC",
            rel_file: "src/main.rs",
            extra_file: None,
            bad_src: "fn f() { panic!(\"boom\"); }",
            good_src: "fn f() -> Result<(), &'static str> { Err(\"bad state\") }",
        },
        RuleCase {
            rule_id: "RUST_DROP_PANIC",
            rel_file: "src/main.rs",
            extra_file: None,
            bad_src: "struct G; impl Drop for G { fn drop(&mut self) { Some(1).unwrap(); } }",
            good_src: "struct G; impl Drop for G { fn drop(&mut self) { let _x = 1; } }",
        },
        RuleCase {
            rule_id: "RUST_DBG_OR_TODO",
            rel_file: "src/main.rs",
            extra_file: None,
            bad_src: "fn f(x: i32) -> i32 { dbg!(x) }",
            good_src: "fn f(x: i32) -> i32 { x + 1 }",
        },
        RuleCase {
            rule_id: "RUST_UNDOCUMENTED_UNSAFE",
            rel_file: "src/main.rs",
            extra_file: None,
            bad_src: "fn f() { unsafe { } }",
            good_src: "fn f() {\n    // SAFETY: No pointer dereference or aliasing violation exists.\n    unsafe { }\n}",
        },
        RuleCase {
            rule_id: "RUST_WEAK_SAFETY_COMMENT",
            rel_file: "src/main.rs",
            extra_file: None,
            bad_src: "fn f() {\n    // SAFETY: ok\n    unsafe { }\n}",
            good_src: "fn f() {\n    // SAFETY: Slice index is bounds-checked immediately above this call.\n    unsafe { }\n}",
        },
        RuleCase {
            rule_id: "RUST_ALLOW_WITHOUT_REASON",
            rel_file: "src/main.rs",
            extra_file: None,
            bad_src: "#[allow(clippy::too_many_lines)]\nfn f() {}",
            good_src: "#[expect(clippy::too_many_lines, reason = \"State machine transition table stays readable together\")]\nfn f() {}",
        },
        RuleCase {
            rule_id: "RUST_BROAD_ALLOW",
            rel_file: "src/main.rs",
            extra_file: None,
            bad_src: "#[allow(warnings)]\nfn f() {}",
            good_src: "#[expect(dead_code, reason = \"Retained for Unix platform configuration parity\")]\nfn f() {}",
        },
        RuleCase {
            rule_id: "RUST_TRIVIAL_LINT_REASON",
            rel_file: "src/main.rs",
            extra_file: None,
            bad_src: "#[expect(dead_code, reason = \"fix\")]\nfn f() {}",
            good_src: "#[expect(dead_code, reason = \"Used by Windows backend only under conditional cfg\")]\nfn f() {}",
        },
        RuleCase {
            rule_id: "RUST_PRINTLN_IN_LIB",
            rel_file: "src/helpers.rs",
            extra_file: Some(("Cargo.toml", "[package]\nname = \"mylib\"\n")),
            bad_src: "pub fn f() { println!(\"hello\"); }",
            good_src: "pub fn f() -> &'static str { \"hello\" }",
        },
        RuleCase {
            rule_id: "RUST_RAW_BOOL_PARAM",
            rel_file: "src/main.rs",
            extra_file: None,
            bad_src: "fn save(force: bool) { let _ = force; }",
            good_src: "enum Mode { Keep, Force } fn save(mode: Mode) { let _ = mode; }",
        },
        RuleCase {
            rule_id: "RUST_BOX_DYN_ERROR_API",
            rel_file: "src/main.rs",
            extra_file: None,
            bad_src: "pub fn run() -> Result<(), Box<dyn std::error::Error>> { Ok(()) }",
            good_src: "pub fn run() -> Result<(), String> { Ok(()) }",
        },
        RuleCase {
            rule_id: "RUST_MUTEX_ACROSS_AWAIT",
            rel_file: "src/main.rs",
            extra_file: None,
            bad_src: "async fn work(m: &std::sync::Mutex<i32>) { let _g = m.lock(); fetch().await; }",
            good_src: "async fn work(m: &std::sync::Mutex<i32>) { { let _g = m.lock(); } let _m = std::sync::Mutex::new(1); fetch().await; }",
        },
        RuleCase {
            rule_id: "RUST_BLOCKING_IN_ASYNC",
            rel_file: "src/main.rs",
            extra_file: None,
            bad_src: "async fn work() { let _ = std::fs::read_to_string(\"a\"); }",
            good_src: "async fn work() { let _v = 42; }\nfn load_sync() { let _ = std::fs::read_to_string(\"a\"); }",
        },
        RuleCase {
            rule_id: "RUST_SILENT_ERROR_DROP",
            rel_file: "src/main.rs",
            extra_file: None,
            bad_src: "fn f() { let _ = tx.send(1); }",
            good_src: "fn f() -> Result<(), String> { tx.send(1).map_err(|e| e.to_string()) }",
        },
        RuleCase {
            rule_id: "RUST_TRANSMUTE",
            rel_file: "src/main.rs",
            extra_file: None,
            bad_src: "fn f(x: u32) -> i32 { std::mem::transmute(x) }",
            good_src: "fn f(x: u32) -> i32 { i32::from_ne_bytes(x.to_ne_bytes()) }",
        },
        RuleCase {
            rule_id: "RUST_UNBOUNDED_CHANNEL",
            rel_file: "src/main.rs",
            extra_file: None,
            bad_src: "fn f() { let (_tx, _rx) = tokio::sync::mpsc::unbounded_channel::<i32>(); }",
            good_src: "fn f() { let (_tx, _rx) = tokio::sync::mpsc::channel::<i32>(64); }",
        },
        RuleCase {
            rule_id: "RUST_UNREAD_PIPED_STDIO",
            rel_file: "src/main.rs",
            extra_file: None,
            bad_src: "fn f() { let _c = std::process::Command::new(\"ls\").stdout(std::process::Stdio::piped()).spawn(); }",
            good_src: "fn f() { let _c = std::process::Command::new(\"ls\").stdin(std::process::Stdio::piped()).spawn(); let _o = std::process::Command::new(\"ls\").stdout(std::process::Stdio::piped()).spawn().map(|mut c| { let _ = c.stdout.take(); }); }",
        },
        RuleCase {
            rule_id: "RUST_UNBOUNDED_DEFLATE",
            rel_file: "src/main.rs",
            extra_file: None,
            bad_src: "fn f(b: &[u8]) { let mut d = DeflateDecoder::new(b); let mut o = vec![]; d.read_to_end(&mut o); }",
            good_src: "fn f(b: &[u8]) { let d = DeflateDecoder::new(b).take(1024); let mut o = vec![]; d.read_to_end(&mut o); }",
        },
        RuleCase {
            rule_id: "RUST_SQLITE_DEFERRED_TX",
            rel_file: "src/main.rs",
            extra_file: None,
            bad_src: "fn f(conn: &Conn) { let _tx = conn.transaction(); let _s = \"BEGIN DEFERRED\"; }",
            good_src: "fn has_sql_begin_deferred(conn: &Conn) { let _tx = conn.transaction_with_behavior(Immediate); }",
        },
        RuleCase {
            rule_id: "RUST_UNCACHED_REGEX",
            rel_file: "src/main.rs",
            extra_file: None,
            bad_src: "fn f(s: &str) -> bool { Regex::new(\"abc\").is_ok() }",
            good_src: "fn f() { static RE: OnceLock<Regex> = OnceLock::new(); let _ = &RE; }",
        },
        RuleCase {
            rule_id: "RUST_WILDCARD_REEXPORT",
            rel_file: "src/main.rs",
            extra_file: None,
            bad_src: "pub use inner::*;",
            good_src: "pub use inner::Widget;",
        },
        RuleCase {
            rule_id: "RUST_MISSING_MOD_FILE",
            rel_file: "src/main.rs",
            extra_file: None,
            bad_src: "mod phantom_module;",
            good_src: "mod phantom_module {}",
        },
        RuleCase {
            rule_id: "RUST_CLONE_DENSITY",
            rel_file: "src/main.rs",
            extra_file: None,
            bad_src: "fn f(s: String) {\nlet _ = (s.clone(), s.clone(), s.clone(), s.clone(), s.clone(), s.clone(), s.clone(), s.clone());\n}",
            good_src: "fn f(s: &str) { let _ = (s, s); }",
        },
        RuleCase {
            rule_id: "RUST_UNPINNED_GIT_DEP",
            rel_file: "Cargo.toml",
            extra_file: None,
            bad_src: "[package]\nname = \"demo\"\n[dependencies]\nfoo = { git = \"https://example.com/foo.git\" }",
            good_src: "[package]\nname = \"demo\"\n[dependencies]\nfoo = { git = \"https://example.com/foo.git\", rev = \"abc1234\" }",
        },
        RuleCase {
            rule_id: "RUST_WILDCARD_DEP_VERSION",
            rel_file: "Cargo.toml",
            extra_file: None,
            bad_src: "[package]\nname = \"demo\"\n[dependencies]\nfoo = \"*\"",
            good_src: "[package]\nname = \"demo\"\n[dependencies]\nfoo = \"1.0\"",
        },
        RuleCase {
            rule_id: "RUST_TOKIO_FULL_IN_LIB",
            rel_file: "Cargo.toml",
            extra_file: Some(("src/lib.rs", "pub fn ok() {}")),
            bad_src: "[package]\nname = \"demo\"\n[dependencies]\ntokio = { version = \"1\", features = [\"full\"] }",
            good_src: "[package]\nname = \"demo\"\n[dependencies]\ntokio = { version = \"1\", features = [\"sync\"] }",
        },
        RuleCase {
            rule_id: "RUST_OPENSSL_SYS_DEP",
            rel_file: "Cargo.toml",
            extra_file: None,
            bad_src: "[package]\nname = \"demo\"\n[dependencies]\nopenssl = \"0.10\"",
            good_src: "[package]\nname = \"demo\"\n[dependencies]\nrustls = \"0.23\"",
        },
        RuleCase {
            rule_id: "RUST_OVERFLOW_CHECKS_DISABLED",
            rel_file: "Cargo.toml",
            extra_file: None,
            bad_src: "[package]\nname = \"demo\"\n[profile.release]\noverflow-checks = false",
            good_src: "[package]\nname = \"demo\"\n[profile.release]\noverflow-checks = true",
        },
        RuleCase {
            rule_id: "RUST_DENY_WARNINGS_IN_SRC",
            rel_file: "src/main.rs",
            extra_file: None,
            bad_src: "#![deny(warnings)]\nfn main() {}",
            good_src: "#![forbid(unsafe_code)]\nfn main() {}",
        },
        RuleCase {
            rule_id: "RUST_ALLOW_OVER_EXPECT",
            rel_file: "src/main.rs",
            extra_file: None,
            bad_src: "#[allow(dead_code, reason = \"Retained for Unix backend configuration parity\")]\nfn helper() {}",
            good_src: "#[expect(dead_code, reason = \"Retained for Unix backend configuration parity\")]\nfn helper() {}",
        },
        RuleCase {
            rule_id: "RUST_BORROWED_OWNED_PARAM",
            rel_file: "src/main.rs",
            extra_file: None,
            bad_src: "fn greet(name: &String) -> usize { name.len() }",
            good_src: "fn greet(name: &str) -> usize { name.len() }",
        },
        RuleCase {
            rule_id: "RUST_GLOB_IMPORT",
            rel_file: "src/main.rs",
            extra_file: None,
            bad_src: "use std::collections::*;\nfn main() {}",
            good_src: "use std::collections::BTreeMap;\nfn main() { let _m: BTreeMap<u8, u8> = BTreeMap::new(); }",
        },
        RuleCase {
            rule_id: "RUST_POISON_INTO_INNER",
            rel_file: "src/main.rs",
            extra_file: None,
            bad_src: "use std::sync::Mutex;\nfn read(m: &Mutex<i32>) -> i32 { *m.lock().unwrap_or_else(|e| e.into_inner()) }",
            good_src: "use std::sync::Mutex;\nfn read(m: &Mutex<i32>) -> Result<i32, &'static str> { m.lock().map(|g| *g).map_err(|_| \"mutex poisoned\") }",
        },
        RuleCase {
            rule_id: "RUST_MEM_FORGET",
            rel_file: "src/main.rs",
            extra_file: None,
            bad_src: "fn leak(s: String) { std::mem::forget(s); }",
            good_src: "fn keep(s: String) -> std::mem::ManuallyDrop<String> { std::mem::ManuallyDrop::new(s) }",
        },
        RuleCase {
            rule_id: "RUST_UNJUSTIFIED_IGNORE_TEST",
            rel_file: "tests/integration.rs",
            extra_file: None,
            bad_src: "#[test]\n#[ignore]\nfn live_db() {}",
            good_src: "#[test]\n#[ignore = \"Requires live Postgres socket running on localhost:5432\"]\nfn live_db() {}",
        },
    ];

    let tested_ids: BTreeSet<&str> = cases.iter().map(|c| c.rule_id).collect();
    let catalog_ids: BTreeSet<&str> = RUST_RULES.iter().map(|r| r.id).collect();
    assert_eq!(
        tested_ids, catalog_ids,
        "Every rule in RUST_RULES must have an Able-to-fail fixture test"
    );

    for case in cases {
        let mut bad_files = vec![(case.rel_file, case.bad_src)];
        let mut good_files = vec![(case.rel_file, case.good_src)];
        if case.rule_id == "RUST_PRINTLN_IN_LIB" {
            bad_files.push(("src/lib.rs", "pub mod helpers;"));
            good_files.push(("src/lib.rs", "pub mod helpers;"));
        }
        if let Some(extra) = case.extra_file {
            bad_files.push(extra);
            good_files.push(extra);
        }

        let bad_hits = scan_fixture(&bad_files).unwrap();
        assert!(
            bad_hits.iter().any(|f| f.rule_id == case.rule_id),
            "Rule {} failed to fire on broken fixture:\n{}",
            case.rule_id,
            case.bad_src
        );

        let good_hits = scan_fixture(&good_files).unwrap();
        assert!(
            !good_hits.iter().any(|f| f.rule_id == case.rule_id),
            "Rule {} false-fired on clean fixture:\n{}\nFindings: {:?}",
            case.rule_id,
            case.good_src,
            good_hits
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
        config: &cfg,
    };
    let scan = RustPack.scan_static(&ctx);
    let _ = fs::remove_dir_all(&dir);

    assert_eq!(scan.assumptions.allow_attributes, 1);
    assert_eq!(scan.assumptions.unsafe_blocks, 1);
    assert_eq!(scan.assumptions.ffi_externs, 0);
    assert_eq!(scan.assumptions.inline_asm, 0);
}
