//! Builds and serializes verification receipts with explicit taint tracking.

use std::collections::BTreeMap;

use core_contract::json::{JsonStyle, Value, int_from_usize, parse_json, to_json_string};
use core_contract::types::{
    AuditSummary, CodeAssumptions, Status, StepResult, VerificationReceipt,
};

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
pub fn build_receipt(input: ReceiptInput) -> VerificationReceipt {
    let mut verified_steps = Vec::new();
    let mut failed_steps = Vec::new();
    let mut degraded_steps = Vec::new();

    for step in input.steps {
        match step.status {
            Status::Pass => verified_steps.push(step.name),
            Status::Fail => failed_steps.push(step.name),
            Status::Degraded => degraded_steps.push(step.name),
        }
    }

    let status = if !failed_steps.is_empty() {
        Status::Fail
    } else if !degraded_steps.is_empty() {
        Status::Degraded
    } else {
        Status::Pass
    };

    let mut taint_reasons = Vec::new();
    if !input.skipped_steps.is_empty() {
        taint_reasons.push(format!(
            "Skipped required or optional checks ({}). Re-run `deslop gate` without `--skip` before merging.",
            input.skipped_steps.join(", ")
        ));
    }
    if !degraded_steps.is_empty() {
        taint_reasons.push(format!(
            "Missing optional verification tools caused degraded steps ({}). Install the missing tools shown by `deslop doctor` so checks actually run.",
            degraded_steps.join(", ")
        ));
    }
    if input.assumptions.waived_count > 0 {
        taint_reasons.push(format!(
            "{} active rule waiver(s) suppress static checks. Review .deslop/waivers.json or inline `deslop:allow` comments.",
            input.assumptions.waived_count
        ));
    }
    if input.assumptions.expired_waivers > 0 {
        taint_reasons.push(format!(
            "{} rule waiver(s) have expired past their deadline. Fix the underlying finding and delete the entry from .deslop/waivers.json (or update expires_on / re-run `deslop waive`).",
            input.assumptions.expired_waivers
        ));
    }
    if input.git_dirty == GitDirtyState::Dirty {
        taint_reasons.push(
            "Working tree has uncommitted edits — commit your changes and re-run `deslop gate` before relying on this receipt."
                .to_string(),
        );
    }
    if input.assumptions.unsafe_blocks > 0 {
        taint_reasons.push(format!(
            "{} `unsafe` block(s) in production code rely on manual safety invariants. Audit adjacent `// SAFETY:` comments or remove unnecessary low-level blocks before merging.",
            input.assumptions.unsafe_blocks
        ));
    }
    if input.assumptions.ffi_externs > 0 {
        taint_reasons.push(format!(
            "{} `extern` foreign-function boundary(ies) exist outside Rust's safety guarantees. Audit adjacent `// SAFETY:` comments or minimize FFI exposure before merging.",
            input.assumptions.ffi_externs
        ));
    }
    if input.assumptions.inline_asm > 0 {
        taint_reasons.push(format!(
            "{} inline assembly block(s) exist outside compiler verification. Audit adjacent `// SAFETY:` invariants or replace with safe portable Rust before merging.",
            input.assumptions.inline_asm
        ));
    }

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
        verified_steps,
        failed_steps,
        degraded_steps,
        skipped_steps: input.skipped_steps,
        assumptions: input.assumptions,
        audit: input.audit,
    }
}

/// Serializes `VerificationReceipt` to pretty JSON.
#[must_use]
pub fn receipt_to_json(receipt: &VerificationReceipt) -> String {
    let mut root = BTreeMap::new();
    root.insert(
        "schema_version".to_string(),
        Value::Int(i64::from(receipt.schema_version)),
    );
    root.insert(
        "generated_at".to_string(),
        Value::Str(receipt.generated_at.clone()),
    );
    root.insert(
        "git_head".to_string(),
        receipt
            .git_head
            .as_ref()
            .map_or(Value::Null, |s| Value::Str(s.clone())),
    );
    root.insert("git_dirty".to_string(), Value::Bool(receipt.git_dirty));
    root.insert(
        "status".to_string(),
        Value::Str(receipt.status.as_str().to_string()),
    );
    root.insert("tainted".to_string(), Value::Bool(receipt.tainted));
    root.insert(
        "taint_reasons".to_string(),
        str_vec_value(&receipt.taint_reasons),
    );
    root.insert(
        "verified_steps".to_string(),
        str_vec_value(&receipt.verified_steps),
    );
    root.insert(
        "failed_steps".to_string(),
        str_vec_value(&receipt.failed_steps),
    );
    root.insert(
        "degraded_steps".to_string(),
        str_vec_value(&receipt.degraded_steps),
    );
    root.insert(
        "skipped_steps".to_string(),
        str_vec_value(&receipt.skipped_steps),
    );
    root.insert(
        "toolchain_versions".to_string(),
        str_map_value(&receipt.toolchain_versions),
    );
    root.insert(
        "lockfile_hashes".to_string(),
        str_map_value(&receipt.lockfile_hashes),
    );

    let mut assumptions = BTreeMap::new();
    assumptions.insert(
        "waived_count".to_string(),
        int_from_usize(receipt.assumptions.waived_count),
    );
    assumptions.insert(
        "expired_waivers".to_string(),
        int_from_usize(receipt.assumptions.expired_waivers),
    );
    assumptions.insert(
        "allow_attributes".to_string(),
        int_from_usize(receipt.assumptions.allow_attributes),
    );
    assumptions.insert(
        "unsafe_blocks".to_string(),
        int_from_usize(receipt.assumptions.unsafe_blocks),
    );
    assumptions.insert(
        "ffi_externs".to_string(),
        int_from_usize(receipt.assumptions.ffi_externs),
    );
    assumptions.insert(
        "inline_asm".to_string(),
        int_from_usize(receipt.assumptions.inline_asm),
    );
    assumptions.insert(
        "project_waivers".to_string(),
        str_vec_value(&receipt.assumptions.project_waivers),
    );
    root.insert("assumptions".to_string(), Value::Object(assumptions));

    let mut audit = BTreeMap::new();
    audit.insert(
        "files_scanned".to_string(),
        int_from_usize(receipt.audit.files_scanned),
    );
    audit.insert("errors".to_string(), int_from_usize(receipt.audit.errors));
    audit.insert(
        "warnings".to_string(),
        int_from_usize(receipt.audit.warnings),
    );
    audit.insert(
        "waived_count".to_string(),
        int_from_usize(receipt.audit.waived_count),
    );
    audit.insert(
        "stale_waivers".to_string(),
        int_from_usize(receipt.audit.stale_waivers),
    );
    audit.insert(
        "score".to_string(),
        Value::Int(i64::from(receipt.audit.score)),
    );
    audit.insert(
        "duration_ms".to_string(),
        Value::Int(i64::try_from(receipt.audit.duration_ms).unwrap_or(i64::MAX)),
    );
    root.insert("audit".to_string(), Value::Object(audit));

    to_json_string(&Value::Object(root), JsonStyle::Pretty)
}

/// Parses a `VerificationReceipt` from JSON text.
///
/// # Errors
/// Returns a clear diagnostic when required receipt fields are missing or malformed.
pub fn receipt_from_json(raw: &str) -> Result<VerificationReceipt, String> {
    let val = parse_json(raw)?;
    let obj = val.as_object().ok_or_else(|| {
        "Receipt file must be a JSON object produced by `deslop gate --receipt`.".to_string()
    })?;
    let status_str = req_str(obj, "status")?;
    let status = match status_str {
        "pass" => Status::Pass,
        "fail" => Status::Fail,
        "degraded" => Status::Degraded,
        _ => {
            return Err(format!(
                "Invalid receipt status '{status_str}'; expected 'pass', 'fail', or 'degraded'."
            ));
        }
    };
    let assumptions_obj = obj
        .get("assumptions")
        .and_then(Value::as_object)
        .ok_or_else(|| "Receipt JSON is missing the 'assumptions' object. Generate a valid receipt with `deslop gate --receipt <path>`.".to_string())?;
    let audit_obj = obj
        .get("audit")
        .and_then(Value::as_object)
        .ok_or_else(|| "Receipt JSON is missing the 'audit' object. Generate a valid receipt with `deslop gate --receipt <path>`.".to_string())?;

    let schema_raw = obj
        .get("schema_version")
        .and_then(Value::as_usize)
        .unwrap_or(1);
    let schema_version = u32::try_from(schema_raw).unwrap_or(1);
    let score_raw = audit_obj
        .get("score")
        .and_then(Value::as_usize)
        .unwrap_or(0);
    let dur_raw = audit_obj
        .get("duration_ms")
        .and_then(Value::as_usize)
        .unwrap_or(0);

    Ok(VerificationReceipt {
        schema_version,
        generated_at: req_str(obj, "generated_at")?.to_string(),
        git_head: obj
            .get("git_head")
            .and_then(Value::as_str)
            .map(ToString::to_string),
        git_dirty: matches!(obj.get("git_dirty"), Some(Value::Bool(true))),
        toolchain_versions: read_str_map(obj.get("toolchain_versions")),
        lockfile_hashes: read_str_map(obj.get("lockfile_hashes")),
        status,
        tainted: match obj.get("tainted") {
            Some(Value::Bool(b)) => *b,
            _ => return Err("Receipt JSON is missing boolean 'tainted'. Generate a valid receipt with `deslop gate --receipt <path>`.".to_string()),
        },
        taint_reasons: read_str_vec(obj.get("taint_reasons")),
        verified_steps: read_str_vec(obj.get("verified_steps")),
        failed_steps: read_str_vec(obj.get("failed_steps")),
        degraded_steps: read_str_vec(obj.get("degraded_steps")),
        skipped_steps: read_str_vec(obj.get("skipped_steps")),
        assumptions: CodeAssumptions {
            waived_count: read_usize(assumptions_obj, "waived_count"),
            expired_waivers: read_usize(assumptions_obj, "expired_waivers"),
            allow_attributes: read_usize(assumptions_obj, "allow_attributes"),
            unsafe_blocks: read_usize(assumptions_obj, "unsafe_blocks"),
            ffi_externs: read_usize(assumptions_obj, "ffi_externs"),
            inline_asm: read_usize(assumptions_obj, "inline_asm"),
            project_waivers: read_str_vec(assumptions_obj.get("project_waivers")),
        },
        audit: AuditSummary {
            files_scanned: read_usize(audit_obj, "files_scanned"),
            errors: read_usize(audit_obj, "errors"),
            warnings: read_usize(audit_obj, "warnings"),
            waived_count: read_usize(audit_obj, "waived_count"),
            stale_waivers: read_usize(audit_obj, "stale_waivers"),
            score: u32::try_from(score_raw).unwrap_or(0),
            duration_ms: u64::try_from(dur_raw).unwrap_or(0),
        },
    })
}

fn str_vec_value(items: &[String]) -> Value {
    Value::Array(items.iter().cloned().map(Value::Str).collect())
}

fn str_map_value(map: &BTreeMap<String, String>) -> Value {
    let mut out = BTreeMap::new();
    for (k, v) in map {
        out.insert(k.clone(), Value::Str(v.clone()));
    }
    Value::Object(out)
}

fn req_str<'a>(obj: &'a BTreeMap<String, Value>, key: &str) -> Result<&'a str, String> {
    obj.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("Receipt JSON is missing string field '{key}'. Generate a valid receipt with `deslop gate --receipt <path>`."))
}

fn read_str_vec(val: Option<&Value>) -> Vec<String> {
    val.and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(ToString::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn read_str_map(val: Option<&Value>) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    if let Some(obj) = val.and_then(Value::as_object) {
        for (k, v) in obj {
            if let Some(s) = v.as_str() {
                out.insert(k.clone(), s.to_string());
            }
        }
    }
    out
}

fn read_usize(obj: &BTreeMap<String, Value>, key: &str) -> usize {
    obj.get(key).and_then(Value::as_usize).unwrap_or(0)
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
            steps: vec![StepResult {
                name: "static_audit".to_string(),
                layer: Layer::StaticD0,
                status: Status::Pass,
                duration_ms: 12,
                summary: "0 errors, 0 warnings".to_string(),
                details: Vec::new(),
            }],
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
        assert_eq!(receipt.status, Status::Pass);
        let serialized = receipt_to_json(&receipt);
        let reparsed = receipt_from_json(&serialized).unwrap();
        assert_eq!(receipt, reparsed);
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
        assert_eq!(receipt.taint_reasons.len(), 3);
    }
}
