//! Regression diffing between a base verification receipt and a head receipt (`deslop inspect --diff`).

use std::collections::BTreeMap;

use core_contract::json::{JsonStyle, Value, to_json_string};
use core_contract::types::VerificationReceipt;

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

/// Compares `base` vs. `head` and explains every regression in plain language.
#[must_use]
pub fn diff_receipts(base: &VerificationReceipt, head: &VerificationReceipt) -> ReceiptDiff {
    let waived_delta = delta_usize(head.assumptions.waived_count, base.assumptions.waived_count);
    let expired_waivers_delta = delta_usize(
        head.assumptions.expired_waivers,
        base.assumptions.expired_waivers,
    );
    let allow_attributes_delta = delta_usize(
        head.assumptions.allow_attributes,
        base.assumptions.allow_attributes,
    );
    let unsafe_blocks_delta = delta_usize(
        head.assumptions.unsafe_blocks,
        base.assumptions.unsafe_blocks,
    );
    let ffi_externs_delta = delta_usize(head.assumptions.ffi_externs, base.assumptions.ffi_externs);
    let inline_asm_delta = delta_usize(head.assumptions.inline_asm, base.assumptions.inline_asm);
    let skipped_steps_delta = delta_usize(head.skipped_steps.len(), base.skipped_steps.len());
    let degraded_steps_delta = delta_usize(head.degraded_steps.len(), base.degraded_steps.len());
    let errors_delta = delta_usize(head.audit.errors, base.audit.errors);
    let warnings_delta = delta_usize(head.audit.warnings, base.audit.warnings);
    let tests_passed_delta = delta_usize(head.tests.passed, base.tests.passed);
    let tests_ignored_delta = delta_usize(head.tests.ignored, base.tests.ignored);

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
    if waived_delta > 0 {
        regression_reasons.push(format!(
            "Active rule waivers increased by +{waived_delta}. Fix the code instead of hiding violations behind new waivers."
        ));
    }
    if expired_waivers_delta > 0 {
        regression_reasons.push(format!(
            "Expired waivers increased by +{expired_waivers_delta}. Resolve or remove expired waivers."
        ));
    }
    if allow_attributes_delta > 0 {
        regression_reasons.push(format!(
            "Lint #[allow] suppressions increased by +{allow_attributes_delta}. Fix the underlying lint or replace #[allow] with a narrowly scoped `#[expect(..., reason = \"...\")]`."
        ));
    }
    if unsafe_blocks_delta > 0 {
        regression_reasons.push(format!(
            "Production `unsafe` blocks increased by +{unsafe_blocks_delta}. Audit adjacent `// SAFETY:` invariants or remove the `unsafe` block before merging."
        ));
    }
    if ffi_externs_delta > 0 {
        regression_reasons.push(format!(
            "Production `extern` foreign-function (FFI) boundaries increased by +{ffi_externs_delta}. Audit adjacent `// SAFETY:` invariants or minimize FFI exposure before merging."
        ));
    }
    if inline_asm_delta > 0 {
        regression_reasons.push(format!(
            "Inline assembly blocks increased by +{inline_asm_delta}. Audit adjacent `// SAFETY:` invariants or replace with safe portable code before merging."
        ));
    }
    if skipped_steps_delta > 0 {
        regression_reasons.push(format!(
            "Skipped gate steps increased by +{skipped_steps_delta}. Re-run `deslop gate` without `--skip`."
        ));
    }
    if degraded_steps_delta > 0 {
        regression_reasons.push(format!(
            "Degraded gate steps increased by +{degraded_steps_delta}. Run `deslop doctor` to install the missing tool(s) and re-run `deslop gate`."
        ));
    }
    if errors_delta > 0 {
        regression_reasons.push(format!(
            "Static audit errors increased by +{errors_delta}. Run `deslop check` to inspect and fix each finding."
        ));
    }
    if warnings_delta > 0 {
        regression_reasons.push(format!(
            "Static audit warnings increased by +{warnings_delta}. Run `deslop check` to inspect and fix each warning."
        ));
    }
    if base.tests.passed > 0 && head.tests.passed < base.tests.passed {
        let dropped = base.tests.passed.saturating_sub(head.tests.passed);
        regression_reasons.push(format!(
            "Passing test count shrank by -{dropped} ({} -> {}). Restore deleted tests or explain intentional removals.",
            base.tests.passed, head.tests.passed
        ));
    }
    if tests_ignored_delta > 0 {
        regression_reasons.push(format!(
            "Ignored/skipped test count increased by +{tests_ignored_delta} ({} -> {}). Fix ignored tests instead of silencing them.",
            base.tests.ignored, head.tests.ignored
        ));
    }

    ReceiptDiff {
        regressed: !regression_reasons.is_empty(),
        base_git_head: base.git_head.clone(),
        head_git_head: head.git_head.clone(),
        base_tainted: base.tainted,
        head_tainted: head.tainted,
        waived_delta,
        expired_waivers_delta,
        allow_attributes_delta,
        unsafe_blocks_delta,
        ffi_externs_delta,
        inline_asm_delta,
        skipped_steps_delta,
        degraded_steps_delta,
        errors_delta,
        warnings_delta,
        tests_passed_delta,
        tests_ignored_delta,
        regression_reasons,
    }
}

/// Serializes `ReceiptDiff` to JSON.
#[must_use]
pub fn diff_to_json(diff: &ReceiptDiff) -> String {
    let mut obj = BTreeMap::new();
    obj.insert("regressed".to_string(), Value::Bool(diff.regressed));
    obj.insert(
        "base_git_head".to_string(),
        diff.base_git_head
            .as_ref()
            .map_or(Value::Null, |s| Value::Str(s.clone())),
    );
    obj.insert(
        "head_git_head".to_string(),
        diff.head_git_head
            .as_ref()
            .map_or(Value::Null, |s| Value::Str(s.clone())),
    );
    obj.insert("base_tainted".to_string(), Value::Bool(diff.base_tainted));
    obj.insert("head_tainted".to_string(), Value::Bool(diff.head_tainted));
    obj.insert("waived_delta".to_string(), Value::Int(diff.waived_delta));
    obj.insert(
        "expired_waivers_delta".to_string(),
        Value::Int(diff.expired_waivers_delta),
    );
    obj.insert(
        "allow_attributes_delta".to_string(),
        Value::Int(diff.allow_attributes_delta),
    );
    obj.insert(
        "unsafe_blocks_delta".to_string(),
        Value::Int(diff.unsafe_blocks_delta),
    );
    obj.insert(
        "ffi_externs_delta".to_string(),
        Value::Int(diff.ffi_externs_delta),
    );
    obj.insert(
        "inline_asm_delta".to_string(),
        Value::Int(diff.inline_asm_delta),
    );
    obj.insert(
        "skipped_steps_delta".to_string(),
        Value::Int(diff.skipped_steps_delta),
    );
    obj.insert(
        "degraded_steps_delta".to_string(),
        Value::Int(diff.degraded_steps_delta),
    );
    obj.insert("errors_delta".to_string(), Value::Int(diff.errors_delta));
    obj.insert(
        "warnings_delta".to_string(),
        Value::Int(diff.warnings_delta),
    );
    obj.insert(
        "tests_passed_delta".to_string(),
        Value::Int(diff.tests_passed_delta),
    );
    obj.insert(
        "tests_ignored_delta".to_string(),
        Value::Int(diff.tests_ignored_delta),
    );
    obj.insert(
        "regression_reasons".to_string(),
        Value::Array(
            diff.regression_reasons
                .iter()
                .cloned()
                .map(Value::Str)
                .collect(),
        ),
    );
    to_json_string(&Value::Object(obj), JsonStyle::Pretty)
}

fn delta_usize(head: usize, base: usize) -> i64 {
    let h = i64::try_from(head).unwrap_or(i64::MAX);
    let b = i64::try_from(base).unwrap_or(i64::MAX);
    h.saturating_sub(b)
}

#[cfg(test)]
mod tests {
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
    }
}
