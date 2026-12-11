//! Builds verification receipts with explicit taint tracking and re-exports receipt JSON codecs.

use std::collections::BTreeMap;

use core_contract::types::{
    AuditSummary, CodeAssumptions, Status, StepResult, TestCounts, VerificationReceipt,
};

pub use crate::codec::{receipt_from_json, receipt_to_json};

/// Whether the git working tree had uncommitted changes when the gate ran.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GitDirtyState {
    /// Working tree matches `HEAD` cleanly.
    Clean,
    /// Uncommitted tracked or untracked changes exist.
    Dirty,
}

/// Inputs collected during a `deslop gate` run.
#[derive(Debug, Clone)]
pub struct ReceiptInput {
    /// UTC ISO-8601 timestamp.
    pub generated_at: String,
    /// Git `HEAD` commit SHA, if inside a repository.
    pub git_head: Option<String>,
    /// Working tree cleanliness.
    pub git_dirty: GitDirtyState,
    /// Discovered tool versions.
    pub toolchain_versions: BTreeMap<String, String>,
    /// Lockfile hashes (`Cargo.lock`, `go.sum`, etc.).
    pub lockfile_hashes: BTreeMap<String, String>,
    /// Step outcomes in execution order.
    pub steps: Vec<StepResult>,
    /// Explicitly skipped step names.
    pub skipped_steps: Vec<String>,
    /// Waivers and safety escape hatches observed in production code.
    pub assumptions: CodeAssumptions,
    /// Aggregate static audit summary.
    pub audit: AuditSummary,
}

/// Constructs a `VerificationReceipt`, marking `tainted = true` whenever verification
/// was skipped, degraded by missing tools, waived, expired, dirty, or contains unverified `unsafe`.
#[must_use]
pub fn build_receipt(mut input: ReceiptInput) -> VerificationReceipt {
    let outcomes = collect_step_outcomes(std::mem::take(&mut input.steps));
    let status = derive_overall_status(&outcomes.failed_steps, &outcomes.degraded_steps);
    let taint_reasons = collect_taint_reasons(&input, &outcomes.degraded_steps);
    let tainted = !taint_reasons.is_empty();

    VerificationReceipt {
        schema_version: 1,
        generated_at: input.generated_at,
        git_head: input.git_head,
        git_dirty: input.git_dirty == GitDirtyState::Dirty,
        toolchain_versions: input.toolchain_versions,
        lockfile_hashes: input.lockfile_hashes,
        status,
        tainted,
        taint_reasons,
        verified_steps: outcomes.verified_steps,
        failed_steps: outcomes.failed_steps,
        degraded_steps: outcomes.degraded_steps,
        skipped_steps: input.skipped_steps,
        assumptions: input.assumptions,
        audit: input.audit,
        tests: outcomes.tests,
    }
}

struct StepOutcomes {
    verified_steps: Vec<String>,
    failed_steps: Vec<String>,
    degraded_steps: Vec<String>,
    tests: TestCounts,
}

fn collect_step_outcomes(steps: Vec<StepResult>) -> StepOutcomes {
    let mut out = StepOutcomes {
        verified_steps: Vec::new(),
        failed_steps: Vec::new(),
        degraded_steps: Vec::new(),
        tests: TestCounts::default(),
    };
    for step in steps {
        if let Some(tc) = step.test_counts {
            out.tests.passed = out.tests.passed.saturating_add(tc.passed);
            out.tests.ignored = out.tests.ignored.saturating_add(tc.ignored);
        }
        match step.status {
            Status::Pass => out.verified_steps.push(step.name),
            Status::Fail => out.failed_steps.push(step.name),
            Status::Degraded => out.degraded_steps.push(step.name),
        }
    }
    out
}

fn derive_overall_status(failed_steps: &[String], degraded_steps: &[String]) -> Status {
    if !failed_steps.is_empty() {
        Status::Fail
    } else if !degraded_steps.is_empty() {
        Status::Degraded
    } else {
        Status::Pass
    }
}

fn collect_taint_reasons(input: &ReceiptInput, degraded_steps: &[String]) -> Vec<String> {
    let mut reasons = Vec::new();
    if !input.skipped_steps.is_empty() {
        reasons.push(format!(
            "Skipped required or optional checks ({}). Re-run `deslop gate` without `--skip` before merging.",
            input.skipped_steps.join(", ")
        ));
    }
    if !degraded_steps.is_empty() {
        reasons.push(format!(
            "Missing optional verification tools caused degraded steps ({}). Install the missing tools shown by `deslop doctor` so checks actually run.",
            degraded_steps.join(", ")
        ));
    }
    if input.assumptions.waived_count > 0 {
        reasons.push(format!(
            "{} active rule waiver(s) suppress static checks. Review .deslop/waivers.json or inline `deslop:allow` comments.",
            input.assumptions.waived_count
        ));
    }
    if input.assumptions.expired_waivers > 0 {
        reasons.push(format!(
            "{} rule waiver(s) have expired past their deadline. Fix the underlying finding and delete the entry from .deslop/waivers.json (or update expires_on / re-run `deslop waive`).",
            input.assumptions.expired_waivers
        ));
    }
    if input.git_dirty == GitDirtyState::Dirty {
        reasons.push(
            "Working tree has uncommitted edits — commit your changes and re-run `deslop gate` before relying on this receipt."
                .to_string(),
        );
    }
    if input.assumptions.unsafe_blocks > 0 {
        reasons.push(format!(
            "{} `unsafe` block(s) in production code rely on manual safety invariants. Audit adjacent `// SAFETY:` comments or remove unnecessary low-level blocks before merging.",
            input.assumptions.unsafe_blocks
        ));
    }
    if input.assumptions.ffi_externs > 0 {
        reasons.push(format!(
            "{} `extern` foreign-function (FFI) boundary(ies) exist outside Rust's safety guarantees. Audit adjacent `// SAFETY:` comments or minimize FFI exposure before merging.",
            input.assumptions.ffi_externs
        ));
    }
    if input.assumptions.inline_asm > 0 {
        reasons.push(format!(
            "{} inline assembly block(s) exist outside compiler verification. Audit adjacent `// SAFETY:` invariants or replace with safe portable Rust before merging.",
            input.assumptions.inline_asm
        ));
    }
    reasons
}

#[cfg(test)]
mod tests {
    use super::*;
    use core_contract::types::Layer;

    #[test]
    fn clean_gate_produces_untainted_receipt_and_roundtrips() {
        let receipt = build_receipt(ReceiptInput {
            generated_at: "2026-12-10T10:00:00Z".to_string(),
            git_head: Some("abc1234".to_string()),
            git_dirty: GitDirtyState::Clean,
            toolchain_versions: BTreeMap::from([("rustc".to_string(), "1.100.0".to_string())]),
            lockfile_hashes: BTreeMap::from([(
                "Cargo.lock".to_string(),
                "0123456789abcdef".to_string(),
            )]),
            steps: vec![
                StepResult {
                    name: "static_audit".to_string(),
                    layer: Layer::StaticD0,
                    status: Status::Pass,
                    duration_ms: 12,
                    summary: "0 errors, 0 warnings".to_string(),
                    details: Vec::new(),
                    test_counts: None,
                },
                StepResult {
                    name: "rust_test".to_string(),
                    layer: Layer::BuildD1,
                    status: Status::Pass,
                    duration_ms: 120,
                    summary: "47 passed".to_string(),
                    details: Vec::new(),
                    test_counts: Some(TestCounts {
                        passed: 47,
                        ignored: 0,
                    }),
                },
            ],
            skipped_steps: Vec::new(),
            assumptions: CodeAssumptions::default(),
            audit: AuditSummary {
                files_scanned: 10,
                errors: 0,
                warnings: 0,
                waived_count: 0,
                stale_waivers: 0,
                score: 100,
                duration_ms: 12,
            },
        });

        assert!(!receipt.tainted);
        assert!(!receipt.git_dirty);
        assert_eq!(receipt.status, Status::Pass);
        assert_eq!(receipt.tests.passed, 47);
        let serialized = receipt_to_json(&receipt).unwrap();
        let reparsed = receipt_from_json(&serialized).unwrap();
        assert_eq!(receipt, reparsed);
    }

    #[test]
    fn parses_legacy_receipt_without_tests_field() {
        let legacy = concat!(
            r#"{"schema_version":1,"generated_at":"2026-12-10T10:00:00Z","git_head":null,"git_dirty":false,"#,
            r#""status":"pass","tainted":false,"taint_reasons":[],"verified_steps":[],"failed_steps":[],"#,
            r#""degraded_steps":[],"skipped_steps":[],"toolchain_versions":{},"lockfile_hashes":{},"#,
            r#""assumptions":{"waived_count":0,"expired_waivers":0,"allow_attributes":0,"unsafe_blocks":0,"ffi_externs":0,"inline_asm":0,"project_waivers":[]},"#,
            r#""audit":{"files_scanned":1,"errors":0,"warnings":0,"waived_count":0,"stale_waivers":0,"score":100,"duration_ms":1}}"#,
        );
        let parsed = receipt_from_json(legacy).unwrap();
        assert_eq!(parsed.tests, TestCounts::default());
    }

    #[test]
    fn dirty_tree_and_waivers_taint_receipt_with_plain_reasons() {
        let receipt = build_receipt(ReceiptInput {
            generated_at: "2026-12-10T10:00:00Z".to_string(),
            git_head: Some("abc1234".to_string()),
            git_dirty: GitDirtyState::Dirty,
            toolchain_versions: BTreeMap::new(),
            lockfile_hashes: BTreeMap::new(),
            steps: Vec::new(),
            skipped_steps: vec!["rust_deny".to_string()],
            assumptions: CodeAssumptions {
                waived_count: 2,
                ..CodeAssumptions::default()
            },
            audit: AuditSummary::default(),
        });
        assert!(receipt.tainted);
        assert!(receipt.git_dirty);
        assert_eq!(receipt.taint_reasons.len(), 3);
    }

    #[test]
    fn expired_waivers_unsafe_ffi_and_inline_asm_each_taint_receipt() {
        let receipt = build_receipt(ReceiptInput {
            generated_at: "2026-12-10T10:00:00Z".to_string(),
            git_head: Some("abc1234".to_string()),
            git_dirty: GitDirtyState::Clean,
            toolchain_versions: BTreeMap::new(),
            lockfile_hashes: BTreeMap::new(),
            steps: Vec::new(),
            skipped_steps: Vec::new(),
            assumptions: CodeAssumptions {
                expired_waivers: 1,
                unsafe_blocks: 2,
                ffi_externs: 1,
                inline_asm: 1,
                ..CodeAssumptions::default()
            },
            audit: AuditSummary::default(),
        });
        assert!(receipt.tainted);
        assert!(!receipt.git_dirty);
        assert_eq!(receipt.taint_reasons.len(), 4);
        assert!(receipt.taint_reasons.iter().any(|r| r.contains("expired")));
        assert!(receipt.taint_reasons.iter().any(|r| r.contains("unsafe")));
        assert!(receipt.taint_reasons.iter().any(|r| r.contains("extern")));
        assert!(receipt.taint_reasons.iter().any(|r| r.contains("assembly")));
    }
}
