//! Integration tests for `core-runner` gate orchestration.

use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use core_contract::types::{
    CodeAssumptions, Finding, Lang, Layer, Phase, RuleSpec, Status, StepResult,
};
use core_runner::pack::{
    DoctorCheck, FailFastMode, GateContext, InitAction, LanguagePack, ScanContext,
};
use core_runner::runner::{GateOptions, run_gate};

static RUNNER_SEQ: AtomicU64 = AtomicU64::new(0);

struct FakePack {
    build_status: Status,
}

impl LanguagePack for FakePack {
    fn lang(&self) -> Lang {
        Lang::Rust
    }
    fn rules(&self) -> &'static [RuleSpec] {
        &[]
    }
    fn detect(&self, root: &Path) -> bool {
        root.join("Cargo.toml").is_file()
    }
    fn scan_static(&self, _ctx: &ScanContext<'_>) -> Vec<Finding> {
        Vec::new()
    }
    fn collect_assumptions(&self, _ctx: &ScanContext<'_>) -> CodeAssumptions {
        CodeAssumptions::default()
    }
    fn run_build_steps(&self, ctx: &GateContext<'_>) -> Vec<StepResult> {
        if ctx.skip_steps.iter().any(|s| s == "fake_step") {
            return Vec::new();
        }
        vec![StepResult {
            name: "fake_step".to_string(),
            layer: Layer::BuildD1,
            status: self.build_status,
            duration_ms: 5,
            summary: "fake step outcome".to_string(),
            details: Vec::new(),
            test_counts: None,
        }]
    }
    fn doctor_probes(&self, _root: &Path) -> Vec<DoctorCheck> {
        Vec::new()
    }
    fn init_actions(&self, _root: &Path) -> Vec<InitAction> {
        Vec::new()
    }
}

#[test]
fn runner_gate_honors_pass_degraded_and_skip_tainting() {
    let id = RUNNER_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("deslop-runner-int-{}-{id}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("Cargo.toml"), "[package]\nname = \"demo\"\n").unwrap();

    let pass_pack = FakePack {
        build_status: Status::Pass,
    };
    let opts = GateOptions {
        phase: Phase::PostBuild,
        lang_filter: None,
        skip_steps: Vec::new(),
        fail_fast: FailFastMode::RunAll,
        receipt_path: Some(".deslop/receipt.json".to_string()),
        today_ymd: "2026-12-10".to_string(),
        generated_at: "2026-12-10T10:00:00Z".to_string(),
    };
    let rep = run_gate(&dir, opts.clone(), &[&pass_pack]).unwrap();
    assert_eq!(rep.receipt.status, Status::Pass);
    assert!(!rep.receipt.tainted);
    assert!(dir.join(".deslop/receipt.json").is_file());

    let deg_pack = FakePack {
        build_status: Status::Degraded,
    };
    let rep_deg = run_gate(&dir, opts.clone(), &[&deg_pack]).unwrap();
    assert_eq!(rep_deg.receipt.status, Status::Degraded);
    assert!(rep_deg.receipt.tainted);

    let mut skip_opts = opts;
    skip_opts.skip_steps = vec!["fake_step".to_string()];
    let rep_skip = run_gate(&dir, skip_opts, &[&pass_pack]).unwrap();
    assert!(rep_skip.receipt.tainted);

    let _ = fs::remove_dir_all(&dir);
}
