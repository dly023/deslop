//! Self-explanatory renderers for audit findings, gate summaries, and verification receipts.

use std::collections::BTreeMap;

use core_contract::fs_util::sanitize_terminal_text;
use core_contract::json::{JsonStyle, Value, int_from_usize, to_json_string};
use core_contract::types::{
    AuditSummary, Finding, OutputFormat, Severity, Status, StepResult, VerificationReceipt,
};

use crate::diff::ReceiptDiff;

/// Formats `deslop check` findings and summary into Human, JSON, SARIF 2.1.0, or GitHub Annotations.
#[must_use]
pub fn render_check(findings: &[Finding], summary: &AuditSummary, format: OutputFormat) -> String {
    match format {
        OutputFormat::Human => render_check_human(findings, summary),
        OutputFormat::Json => render_check_json(findings, summary),
        OutputFormat::Sarif => crate::sarif::render_check_sarif(findings),
        OutputFormat::Github => render_check_github(findings),
    }
}

/// Renders a self-explanatory summary of `deslop gate` steps and resulting receipt.
#[must_use]
pub fn render_gate_human(steps: &[StepResult], receipt: &VerificationReceipt) -> String {
    let mut out = String::new();
    out.push_str("=== Verification Gate ===\n");
    for step in steps {
        let badge = match step.status {
            Status::Pass => "PASS",
            Status::Fail => "FAIL",
            Status::Degraded => "DEGRADED",
        };
        out.push_str(&format!(
            "  [{badge:<8}] {:<20} ({} ms) - {}\n",
            step.name,
            step.duration_ms,
            sanitize_terminal_text(&step.summary)
        ));
        for detail in &step.details {
            out.push_str(&format!(
                "             {}\n",
                sanitize_terminal_text(detail)
            ));
        }
    }
    out.push('\n');
    out.push_str(&render_receipt_human(receipt));
    out
}

/// Renders a human-readable receipt trust verdict explaining whether every step ran honestly on clean committed code.
#[must_use]
pub fn render_receipt_human(receipt: &VerificationReceipt) -> String {
    let mut out = String::new();
    let trust_badge = if receipt.status == Status::Fail && receipt.tainted {
        "FAILED (and TAINTED — see reasons below)"
    } else if receipt.status == Status::Fail {
        "FAILED"
    } else if receipt.tainted {
        "TAINTED (incomplete verification, uncommitted edits, or manual safety assumptions — see reasons below)"
    } else {
        "CLEAN (UNTAINTED — all checks ran on committed code with zero waivers)"
    };
    out.push_str(&format!("Receipt Verdict: {trust_badge}\n"));
    out.push_str(&format!("  Generated At : {}\n", receipt.generated_at));
    out.push_str(&format!(
        "  Git Commit   : {}{}\n",
        receipt
            .git_head
            .as_deref()
            .unwrap_or("(not a git repository)"),
        if receipt.git_dirty {
            " (dirty uncommitted working tree)"
        } else {
            ""
        }
    ));
    out.push_str(&format!(
        "  Audit Score  : {}/100 ({} files, {} errors, {} warnings, {} waived)\n",
        receipt.audit.score,
        receipt.audit.files_scanned,
        receipt.audit.errors,
        receipt.audit.warnings,
        receipt.audit.waived_count
    ));
    if receipt.tests.passed > 0 || receipt.tests.ignored > 0 {
        out.push_str(&format!(
            "  Tests        : {} passed, {} ignored\n",
            receipt.tests.passed, receipt.tests.ignored
        ));
    }
    if !receipt.taint_reasons.is_empty() {
        out.push_str("  Why Tainted  :\n");
        for reason in &receipt.taint_reasons {
            out.push_str(&format!("    - {}\n", sanitize_terminal_text(reason)));
        }
    }
    out
}

/// Renders a human-readable `inspect --diff` comparison.
#[must_use]
pub fn render_diff_human(diff: &ReceiptDiff) -> String {
    let mut out = String::new();
    let base_sha = diff.base_git_head.as_deref().unwrap_or("(unknown)");
    let head_sha = diff.head_git_head.as_deref().unwrap_or("(unknown)");
    if diff.regressed {
        out.push_str(&format!(
            "Receipt Diff: REGRESSION DETECTED (base={base_sha} -> head={head_sha})\n"
        ));
        for reason in &diff.regression_reasons {
            out.push_str(&format!("  - {}\n", sanitize_terminal_text(reason)));
        }
    } else {
        out.push_str(&format!(
            "Receipt Diff: OK (base={base_sha} -> head={head_sha}; no regressions in errors, warnings, waivers, unsafe code, or missing checks)\n"
        ));
    }
    out
}

fn render_check_human(findings: &[Finding], summary: &AuditSummary) -> String {
    let mut out = String::new();
    if findings.is_empty() {
        out.push_str(&format!(
            "PASS: Scanned {} files in {} ms — 0 errors, 0 warnings, {} waived (score {}/100).\n",
            summary.files_scanned, summary.duration_ms, summary.waived_count, summary.score
        ));
        return out;
    }

    for f in findings {
        let sev = match f.severity {
            Severity::Error => "ERROR",
            Severity::Warning => "WARN ",
        };
        out.push_str(&format!("[{sev}] {} at {}:{}\n", f.rule_id, f.file, f.line));
        out.push_str(&format!("  What: {}\n", sanitize_terminal_text(&f.what)));
        out.push_str(&format!("  Why : {}\n", sanitize_terminal_text(&f.why)));
        out.push_str(&format!("  Fix : {}\n", sanitize_terminal_text(&f.fix)));
        if !f.snippet.trim().is_empty() {
            out.push_str(&format!(
                "  Code: {}\n",
                sanitize_terminal_text(f.snippet.trim())
            ));
        }
        out.push('\n');
    }

    out.push_str(&format!(
        "Summary: {} error(s), {} warning(s), {} waived, {} stale waiver(s) across {} files in {} ms (score {}/100).\n",
        summary.errors,
        summary.warnings,
        summary.waived_count,
        summary.stale_waivers,
        summary.files_scanned,
        summary.duration_ms,
        summary.score
    ));
    if summary.errors > 0 || summary.warnings > 0 {
        out.push_str("Next step: Fix each finding using its 'Fix' line. For genuinely unavoidable static rule exceptions (never expired/invalid waivers), record a temporary waiver with `deslop waive <RULE_ID> --reason \"<concrete invariant >= 12 chars>\"` (note: active waivers mark receipts TAINTED).\n");
    }
    out
}

fn render_check_json(findings: &[Finding], summary: &AuditSummary) -> String {
    let finding_vals: Vec<Value> = findings
        .iter()
        .map(|f| {
            let mut obj = BTreeMap::new();
            obj.insert("rule_id".to_string(), Value::Str(f.rule_id.clone()));
            obj.insert("lang".to_string(), Value::Str(f.lang.as_str().to_string()));
            obj.insert(
                "layer".to_string(),
                Value::Str(f.layer.as_str().to_string()),
            );
            obj.insert(
                "severity".to_string(),
                Value::Str(f.severity.as_str().to_string()),
            );
            obj.insert("file".to_string(), Value::Str(f.file.clone()));
            obj.insert("line".to_string(), int_from_usize(f.line));
            obj.insert("what".to_string(), Value::Str(f.what.clone()));
            obj.insert("why".to_string(), Value::Str(f.why.clone()));
            obj.insert("fix".to_string(), Value::Str(f.fix.clone()));
            obj.insert("snippet".to_string(), Value::Str(f.snippet.clone()));
            Value::Object(obj)
        })
        .collect();

    let mut sum_obj = BTreeMap::new();
    sum_obj.insert(
        "files_scanned".to_string(),
        int_from_usize(summary.files_scanned),
    );
    sum_obj.insert("errors".to_string(), int_from_usize(summary.errors));
    sum_obj.insert("warnings".to_string(), int_from_usize(summary.warnings));
    sum_obj.insert(
        "waived_count".to_string(),
        int_from_usize(summary.waived_count),
    );
    sum_obj.insert(
        "stale_waivers".to_string(),
        int_from_usize(summary.stale_waivers),
    );
    sum_obj.insert("score".to_string(), Value::Int(i64::from(summary.score)));
    sum_obj.insert(
        "duration_ms".to_string(),
        Value::Int(i64::try_from(summary.duration_ms).unwrap_or(i64::MAX)),
    );

    let mut root = BTreeMap::new();
    root.insert("summary".to_string(), Value::Object(sum_obj));
    root.insert("findings".to_string(), Value::Array(finding_vals));
    to_json_string(&Value::Object(root), JsonStyle::Pretty)
}

fn render_check_github(findings: &[Finding]) -> String {
    let mut out = String::new();
    for f in findings {
        let level = match f.severity {
            Severity::Error => "error",
            Severity::Warning => "warning",
        };
        let msg = sanitize_terminal_text(&format!("[{}] {} — Fix: {}", f.rule_id, f.what, f.fix));
        out.push_str(&format!(
            "::{level} file={},line={}::{msg}\n",
            f.file, f.line
        ));
    }
    out
}
