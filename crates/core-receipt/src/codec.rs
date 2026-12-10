//! JSON serialization and backward-compatible deserialization for `VerificationReceipt`.

use std::collections::BTreeMap;

use core_contract::json::{JsonStyle, Value, int_from_usize, parse_json, to_json_string};
use core_contract::types::{
    AuditSummary, CodeAssumptions, Status, TestCounts, VerificationReceipt,
};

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

    let mut tests_obj = BTreeMap::new();
    tests_obj.insert("passed".to_string(), int_from_usize(receipt.tests.passed));
    tests_obj.insert("ignored".to_string(), int_from_usize(receipt.tests.ignored));
    root.insert("tests".to_string(), Value::Object(tests_obj));

    to_json_string(&Value::Object(root), JsonStyle::Pretty)
}

/// Parses a `VerificationReceipt` from JSON text.
///
/// # Errors
/// Returns a clear diagnostic when required receipt fields are missing or malformed.
pub fn receipt_from_json(raw: &str) -> Result<VerificationReceipt, String> {
    let val = parse_json(raw)?;
    let obj = val
        .as_object()
        .ok_or_else(|| "Receipt file must be a JSON object.".to_string())?;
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
        .ok_or_else(|| "Receipt JSON is missing the 'assumptions' object.".to_string())?;
    let audit_obj = obj
        .get("audit")
        .and_then(Value::as_object)
        .ok_or_else(|| "Receipt JSON is missing the 'audit' object.".to_string())?;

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
            _ => return Err("Receipt JSON is missing boolean 'tainted'.".to_string()),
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
        tests: obj
            .get("tests")
            .and_then(Value::as_object)
            .map_or_else(TestCounts::default, |t| TestCounts {
                passed: read_usize(t, "passed"),
                ignored: read_usize(t, "ignored"),
            }),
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
        .ok_or_else(|| format!("Receipt JSON is missing string field '{key}'."))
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
