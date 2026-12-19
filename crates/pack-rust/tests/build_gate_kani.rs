//! Target-triggered Kani D2 gate step and repository detection tests.

use std::fs;
use std::sync::atomic::{AtomicU64, Ordering};

use core_contract::types::{Layer, Phase, RepoConfig, Status};
use core_runner::pack::{FailFastMode, GateContext, LanguagePack};
use pack_rust::RustPack;
use pack_rust::build_gate::repo_has_kani_proofs;

static KANI_TEST_SEQ: AtomicU64 = AtomicU64::new(0);

fn d1_skips() -> Vec<String> {
    [
        "rust_fmt",
        "rust_clippy",
        "rust_test",
        "rust_doc",
        "rust_deny",
        "rust_machete",
        "rust_deslop_please",
    ]
    .into_iter()
    .map(str::to_string)
    .collect()
}

#[test]
fn detects_kani_proofs_ignoring_target_and_triggers_only_on_pre_pr() {
    let id = KANI_TEST_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("deslop-kani-gate-{}-{id}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::create_dir_all(dir.join("target")).unwrap();
    fs::write(
        dir.join("Cargo.toml"),
        "[package]\nname = \"kani-demo\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    )
    .unwrap();
    fs::write(dir.join("src/lib.rs"), "pub fn safe(x: u32) -> u32 { x }\n").unwrap();
    fs::write(
        dir.join("target/generated.rs"),
        "#[kani::proof]\nfn ignored_target() {}\n",
    )
    .unwrap();

    assert!(!repo_has_kani_proofs(&dir));

    let cfg = RepoConfig::default();
    let skips = d1_skips();
    let no_kani_pre_pr = GateContext {
        root: &dir,
        phase: Phase::PrePr,
        skip_steps: &skips,
        fail_fast: FailFastMode::RunAll,
        config: &cfg,
        snapshot: None,
    };
    assert!(RustPack.run_build_steps(&no_kani_pre_pr).is_empty());

    fs::write(
        dir.join("src/lib.rs"),
        "pub fn safe(x: u32) -> u32 { x }\n#[cfg(kani)]\n#[kani::proof]\nfn check_id() {}\n",
    )
    .unwrap();
    assert!(repo_has_kani_proofs(&dir));

    let post_build_ctx = GateContext {
        root: &dir,
        phase: Phase::PostBuild,
        skip_steps: &skips,
        fail_fast: FailFastMode::RunAll,
        config: &cfg,
        snapshot: None,
    };
    assert!(RustPack.run_build_steps(&post_build_ctx).is_empty());

    let pre_pr_ctx = GateContext {
        root: &dir,
        phase: Phase::PrePr,
        skip_steps: &skips,
        fail_fast: FailFastMode::RunAll,
        config: &cfg,
        snapshot: None,
    };
    let kani_steps = RustPack.run_build_steps(&pre_pr_ctx);
    assert_eq!(kani_steps.len(), 1);
    assert_eq!(kani_steps[0].name, "rust_kani");
    assert_eq!(kani_steps[0].layer, Layer::RuntimeD2);
    assert!(matches!(
        kani_steps[0].status,
        Status::Degraded | Status::Pass | Status::Fail
    ));

    let mut skip_kani = skips;
    skip_kani.push("rust_kani".to_string());
    let skipped_ctx = GateContext {
        root: &dir,
        phase: Phase::PrePr,
        skip_steps: &skip_kani,
        fail_fast: FailFastMode::RunAll,
        config: &cfg,
        snapshot: None,
    };
    assert!(RustPack.run_build_steps(&skipped_ctx).is_empty());

    let _ = fs::remove_dir_all(&dir);
}
