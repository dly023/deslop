//! Regression diffing between a base verification receipt and a head receipt (`deslop inspect --diff`).

use core_contract::types::VerificationReceipt;
use serde_json::json;

/// Signed delta (`head - base`) across all safety, waiver, and gate metrics.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReceiptDiff {
    /// True if head regressed on any safety, waiver, failed-step, or taint criterion.
    pub regressed: bool,
    /// Base commit SHA, if recorded.
    pub base_git_head: Option<String>,
    /// Head commit SHA, if recorded.
    pub head_git_head: Option<String>,
    /// Base taint flag.
    pub base_tainted: bool,
    /// Head taint flag.
    pub head_tainted: bool,
    /// Change in waived findings.
    pub waived_delta: i64,
    /// Change in expired waivers.
    pub expired_waivers_delta: i64,
    /// Change in lint `allow` attributes.
    pub allow_attributes_delta: i64,
    /// Change in production `unsafe` blocks.
    pub unsafe_blocks_delta: i64,
    /// Change in FFI `extern` boundaries.
    pub ffi_externs_delta: i64,
    /// Change in inline assembly blocks.
    pub inline_asm_delta: i64,
    /// Change in skipped gate steps.
    pub skipped_steps_delta: i64,
    /// Change in degraded gate steps.
    pub degraded_steps_delta: i64,
    /// Change in active audit errors.
    pub errors_delta: i64,
    /// Change in active audit warnings.
    pub warnings_delta: i64,
    /// Change in executed passing tests (`head - base`).
    pub tests_passed_delta: i64,
    /// Change in ignored/skipped tests (`head - base`).
    pub tests_ignored_delta: i64,
    /// Self-explanatory list of every detected regression.
    pub regression_reasons: Vec<String>,
}

struct MetricDeltas {
    waived_delta: i64,
    expired_waivers_delta: i64,
    allow_attributes_delta: i64,
    unsafe_blocks_delta: i64,
    ffi_externs_delta: i64,
    inline_asm_delta: i64,
    skipped_steps_delta: i64,
    degraded_steps_delta: i64,
    errors_delta: i64,
    warnings_delta: i64,
    tests_passed_delta: i64,
    tests_ignored_delta: i64,
}

/// Compares `base` vs. `head` and explains every regression in plain language.
#[must_use]
pub fn diff_receipts(base: &VerificationReceipt, head: &VerificationReceipt) -> ReceiptDiff {
    let deltas = compute_deltas(base, head);
    let mut regression_reasons = collect_step_and_safety_regressions(base, head, &deltas);
    collect_test_and_audit_regressions(base, head, &deltas, &mut regression_reasons);

    ReceiptDiff {
        regressed: !regression_reasons.is_empty(),
        base_git_head: base.git_head.clone(),
        head_git_head: head.git_head.clone(),
        base_tainted: base.tainted,
        head_tainted: head.tainted,
        waived_delta: deltas.waived_delta,
        expired_waivers_delta: deltas.expired_waivers_delta,
        allow_attributes_delta: deltas.allow_attributes_delta,
        unsafe_blocks_delta: deltas.unsafe_blocks_delta,
        ffi_externs_delta: deltas.ffi_externs_delta,
        inline_asm_delta: deltas.inline_asm_delta,
        skipped_steps_delta: deltas.skipped_steps_delta,
        degraded_steps_delta: deltas.degraded_steps_delta,
        errors_delta: deltas.errors_delta,
        warnings_delta: deltas.warnings_delta,
        tests_passed_delta: deltas.tests_passed_delta,
        tests_ignored_delta: deltas.tests_ignored_delta,
        regression_reasons,
    }
}

fn compute_deltas(base: &VerificationReceipt, head: &VerificationReceipt) -> MetricDeltas {
    MetricDeltas {
        waived_delta: delta_usize(head.assumptions.waived_count, base.assumptions.waived_count),
        expired_waivers_delta: delta_usize(
            head.assumptions.expired_waivers,
            base.assumptions.expired_waivers,
        ),
        allow_attributes_delta: delta_usize(
            head.assumptions.allow_attributes,
            base.assumptions.allow_attributes,
        ),
        unsafe_blocks_delta: delta_usize(
            head.assumptions.unsafe_blocks,
            base.assumptions.unsafe_blocks,
        ),
        ffi_externs_delta: delta_usize(head.assumptions.ffi_externs, base.assumptions.ffi_externs),
        inline_asm_delta: delta_usize(head.assumptions.inline_asm, base.assumptions.inline_asm),
        skipped_steps_delta: delta_usize(head.skipped_steps.len(), base.skipped_steps.len()),
        degraded_steps_delta: delta_usize(head.degraded_steps.len(), base.degraded_steps.len()),
        errors_delta: delta_usize(head.audit.errors, base.audit.errors),
        warnings_delta: delta_usize(head.audit.warnings, base.audit.warnings),
        tests_passed_delta: delta_usize(head.tests.passed, base.tests.passed),
        tests_ignored_delta: delta_usize(head.tests.ignored, base.tests.ignored),
    }
}

fn collect_step_and_safety_regressions(
    base: &VerificationReceipt,
    head: &VerificationReceipt,
    deltas: &MetricDeltas,
) -> Vec<String> {
    let mut regression_reasons = Vec::new();
    if !head.failed_steps.is_empty() {
        regression_reasons.push(format!(
            "Head receipt has failing gate step(s): {}. Fix these failures before merging.",
            head.failed_steps.join(", ")
        ));
    }
    if !base.tainted && head.tainted {
        regression_reasons.push(format!(
            "Verification became TAINTED (base was clean, head is tainted: {}).",
            head.taint_reasons.join("; ")
        ));
    }
    if deltas.waived_delta > 0 {
        regression_reasons.push(format!(
            "Active rule waivers increased by +{}. Fix the code instead of hiding violations behind new waivers.",
            deltas.waived_delta
        ));
    }
    if deltas.expired_waivers_delta > 0 {
        regression_reasons.push(format!(
            "Expired waivers increased by +{}. Resolve or remove expired waivers.",
            deltas.expired_waivers_delta
        ));
    }
    if deltas.allow_attributes_delta > 0 {
        regression_reasons.push(format!(
            "Lint #[allow] suppressions increased by +{}. Fix the underlying lint or replace #[allow] with a narrowly scoped `#[expect(..., reason = \"...\")]`.",
            deltas.allow_attributes_delta
        ));
    }
    if deltas.unsafe_blocks_delta > 0 {
        regression_reasons.push(format!(
            "Production `unsafe` blocks increased by +{}. Audit adjacent `// SAFETY:` invariants or remove the `unsafe` block before merging.",
            deltas.unsafe_blocks_delta
        ));
    }
    if deltas.ffi_externs_delta > 0 {
        regression_reasons.push(format!(
            "Production `extern` foreign-function (FFI) boundaries increased by +{}. Audit adjacent `// SAFETY:` invariants or minimize FFI exposure before merging.",
            deltas.ffi_externs_delta
        ));
    }
    if deltas.inline_asm_delta > 0 {
        regression_reasons.push(format!(
            "Inline assembly blocks increased by +{}. Audit adjacent `// SAFETY:` invariants or replace with safe portable code before merging.",
            deltas.inline_asm_delta
        ));
    }
    regression_reasons
}

fn collect_test_and_audit_regressions(
    base: &VerificationReceipt,
    head: &VerificationReceipt,
    deltas: &MetricDeltas,
    regression_reasons: &mut Vec<String>,
) {
    if deltas.skipped_steps_delta > 0 {
        regression_reasons.push(format!(
            "Skipped gate steps increased by +{}. Re-run `deslop gate` without `--skip`.",
            deltas.skipped_steps_delta
        ));
    }
    if deltas.degraded_steps_delta > 0 {
        regression_reasons.push(format!(
            "Degraded gate steps increased by +{}. Run `deslop doctor` to install the missing tool(s) and re-run `deslop gate`.",
            deltas.degraded_steps_delta
        ));
    }
    if deltas.errors_delta > 0 {
        regression_reasons.push(format!(
            "Static audit errors increased by +{}. Run `deslop check` to inspect and fix each finding.",
            deltas.errors_delta
        ));
    }
    if deltas.warnings_delta > 0 {
        regression_reasons.push(format!(
            "Static audit warnings increased by +{}. Run `deslop check` to inspect and fix each warning.",
            deltas.warnings_delta
        ));
    }
    if head.tests.passed < base.tests.passed {
        let dropped = base.tests.passed.saturating_sub(head.tests.passed);
        regression_reasons.push(format!(
            "Passing test count shrank by -{dropped} ({} -> {}). Restore deleted tests or explain intentional removals.",
            base.tests.passed, head.tests.passed
        ));
    }
    if deltas.tests_ignored_delta > 0 {
        regression_reasons.push(format!(
            "Ignored/skipped test count increased by +{}. Fix ignored tests instead of silencing them.",
            deltas.tests_ignored_delta
        ));
    }
}

/// Serializes `ReceiptDiff` to JSON.
#[must_use]
pub fn diff_to_json(diff: &ReceiptDiff) -> String {
    let obj = json!({
        "regressed": diff.regressed,
        "base_git_head": diff.base_git_head,
        "head_git_head": diff.head_git_head,
        "base_tainted": diff.base_tainted,
        "head_tainted": diff.head_tainted,
        "waived_delta": diff.waived_delta,
        "expired_waivers_delta": diff.expired_waivers_delta,
        "allow_attributes_delta": diff.allow_attributes_delta,
        "unsafe_blocks_delta": diff.unsafe_blocks_delta,
        "ffi_externs_delta": diff.ffi_externs_delta,
        "inline_asm_delta": diff.inline_asm_delta,
        "skipped_steps_delta": diff.skipped_steps_delta,
        "degraded_steps_delta": diff.degraded_steps_delta,
        "errors_delta": diff.errors_delta,
        "warnings_delta": diff.warnings_delta,
        "tests_passed_delta": diff.tests_passed_delta,
        "tests_ignored_delta": diff.tests_ignored_delta,
        "regression_reasons": diff.regression_reasons,
    });
    format!("{obj:#}\n")
}

fn delta_usize(head: usize, base: usize) -> i64 {
    let h = i64::try_from(head).unwrap_or(i64::MAX);
    let b = i64::try_from(base).unwrap_or(i64::MAX);
    h.saturating_sub(b)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::builder::{GitDirtyState, ReceiptInput, build_receipt};
    use core_contract::types::{AuditSummary, CodeAssumptions};

    #[test]
    fn diff_catches_new_waiver_and_taint_regression() {
        let base = build_receipt(ReceiptInput {
            generated_at: "2026-12-10T10:00:00Z".to_string(),
            git_head: Some("aaa".to_string()),
            git_dirty: GitDirtyState::Clean,
            toolchain_versions: BTreeMap::new(),
            lockfile_hashes: BTreeMap::new(),
            steps: Vec::new(),
            skipped_steps: Vec::new(),
            assumptions: CodeAssumptions::default(),
            audit: AuditSummary::default(),
        });
        let head = build_receipt(ReceiptInput {
            generated_at: "2026-12-10T10:05:00Z".to_string(),
            git_head: Some("bbb".to_string()),
            git_dirty: GitDirtyState::Clean,
            toolchain_versions: BTreeMap::new(),
            lockfile_hashes: BTreeMap::new(),
            steps: Vec::new(),
            skipped_steps: Vec::new(),
            assumptions: CodeAssumptions {
                waived_count: 1,
                ..CodeAssumptions::default()
            },
            audit: AuditSummary::default(),
        });

        let diff = diff_receipts(&base, &head);
        assert!(diff.regressed);
        assert_eq!(diff.waived_delta, 1);
        assert!(!diff.base_tainted);
        assert!(diff.head_tainted);
    }

    #[test]
    fn diff_catches_test_count_shrink_and_ignored_creep() {
        use core_contract::types::{Layer, Status, StepResult, TestCounts};

        let mk = |passed: usize, ignored: usize| {
            build_receipt(ReceiptInput {
                generated_at: "2026-12-10T10:00:00Z".to_string(),
                git_head: Some("aaa".to_string()),
                git_dirty: GitDirtyState::Clean,
                toolchain_versions: BTreeMap::new(),
                lockfile_hashes: BTreeMap::new(),
                steps: vec![StepResult {
                    name: "rust_test".to_string(),
                    layer: Layer::BuildD1,
                    status: Status::Pass,
                    duration_ms: 10,
                    summary: "ok".to_string(),
                    details: Vec::new(),
                    test_counts: Some(TestCounts { passed, ignored }),
                }],
                skipped_steps: Vec::new(),
                assumptions: CodeAssumptions::default(),
                audit: AuditSummary::default(),
            })
        };

        let base = mk(20, 0);
        let shrunk = mk(15, 0);
        let diff_shrink = diff_receipts(&base, &shrunk);
        assert!(diff_shrink.regressed);
        assert_eq!(diff_shrink.tests_passed_delta, -5);

        let ignored = mk(20, 2);
        let diff_ignore = diff_receipts(&base, &ignored);
        assert!(diff_ignore.regressed);
        assert_eq!(diff_ignore.tests_ignored_delta, 2);

        let same = diff_receipts(&base, &mk(20, 0));
        assert!(!same.regressed);

        let json_str = diff_to_json(&diff_shrink);
        let parsed: serde_json::Value = serde_json::from_str(&json_str).unwrap();
        assert_eq!(parsed["regressed"], true);
        assert_eq!(parsed["tests_passed_delta"], -5);
        assert!(!parsed["regression_reasons"].as_array().unwrap().is_empty());
    }

    #[test]
    fn diff_ignores_metric_improvements_and_already_tainted_base() {
        use core_contract::types::{Layer, Status, StepResult};

        let degraded_step = |name: &str| StepResult {
            name: name.to_string(),
            layer: Layer::BuildD1,
            status: Status::Degraded,
            duration_ms: 1,
            summary: "missing".to_string(),
            details: Vec::new(),
            test_counts: None,
        };
        let base = build_receipt(ReceiptInput {
            generated_at: "2026-12-10T10:00:00Z".to_string(),
            git_head: Some("aaa".to_string()),
            git_dirty: GitDirtyState::Dirty,
            toolchain_versions: BTreeMap::new(),
            lockfile_hashes: BTreeMap::new(),
            steps: vec![degraded_step("cargo_deny")],
            skipped_steps: vec!["rust_audit".to_string()],
            assumptions: CodeAssumptions {
                waived_count: 2,
                expired_waivers: 2,
                allow_attributes: 2,
                unsafe_blocks: 2,
                ffi_externs: 2,
                inline_asm: 2,
                project_waivers: Vec::new(),
            },
            audit: AuditSummary {
                files_scanned: 5,
                errors: 2,
                warnings: 2,
                waived_count: 2,
                stale_waivers: 0,
                score: 80,
                duration_ms: 5,
            },
        });
        let head = build_receipt(ReceiptInput {
            generated_at: "2026-12-10T10:05:00Z".to_string(),
            git_head: Some("bbb".to_string()),
            git_dirty: GitDirtyState::Dirty,
            toolchain_versions: BTreeMap::new(),
            lockfile_hashes: BTreeMap::new(),
            steps: Vec::new(),
            skipped_steps: Vec::new(),
            assumptions: CodeAssumptions::default(),
            audit: AuditSummary {
                files_scanned: 5,
                errors: 0,
                warnings: 0,
                waived_count: 0,
                stale_waivers: 0,
                score: 100,
                duration_ms: 5,
            },
        });
        assert!(base.tainted);
        assert!(head.tainted);
        let diff = diff_receipts(&base, &head);
        assert!(!diff.regressed);
        assert!(diff.regression_reasons.is_empty());
        assert_eq!(diff.waived_delta, -2);
        assert_eq!(diff.unsafe_blocks_delta, -2);
        assert_eq!(diff.errors_delta, -2);
        assert_eq!(diff.warnings_delta, -2);
    }
}
