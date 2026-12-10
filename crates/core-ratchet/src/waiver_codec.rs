//! Waiver file loading, schema validation, and JSON serialization helpers.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use core_contract::json::{JsonStyle, Value, parse_json, to_json_string};
use core_contract::time::{ExpiryCheck, check_expiry};
use core_contract::types::{Finding, Lang, Layer, Severity, Waiver};

use crate::reason::validate_reason;

/// Loads `.deslop/waivers.json` (if present) and validates every entry without hiding malformed data.
#[must_use]
pub fn load_project_waivers(root: &Path) -> (Vec<Waiver>, Vec<Finding>) {
    let rel = ".deslop/waivers.json";
    let path = root.join(rel);
    if !path.is_file() {
        return (Vec::new(), Vec::new());
    }
    let raw = match fs::read_to_string(&path) {
        Ok(s) => s,
        Err(err) => {
            return (
                Vec::new(),
                vec![waiver_error_finding(
                    "CORE_INVALID_WAIVER_FILE",
                    rel,
                    1,
                    format!("Could not read '{rel}': {err}."),
                    "Fix file permissions or recreate .deslop/waivers.json with `deslop waive`.",
                )],
            );
        }
    };
    parse_waivers_json(&raw, rel)
}

/// Parses waivers JSON content, returning valid `Waiver` records and findings for any broken entries.
#[must_use]
pub fn parse_waivers_json(raw: &str, rel_path: &str) -> (Vec<Waiver>, Vec<Finding>) {
    let parsed = match parse_json(raw) {
        Ok(v) => v,
        Err(err) => {
            return (
                Vec::new(),
                vec![waiver_error_finding(
                    "CORE_INVALID_WAIVER_FILE",
                    rel_path,
                    1,
                    format!("'.deslop/waivers.json' has invalid JSON syntax: {err}"),
                    "Repair the JSON syntax in .deslop/waivers.json or delete invalid entries cleanly.",
                )],
            );
        }
    };

    let Some(items) = parsed
        .as_object()
        .and_then(|obj| obj.get("waivers"))
        .and_then(Value::as_array)
    else {
        return (
            Vec::new(),
            vec![waiver_error_finding(
                "CORE_INVALID_WAIVER_FILE",
                rel_path,
                1,
                "'.deslop/waivers.json' must be a JSON object with a top-level \"waivers\" array."
                    .to_string(),
                "Format the file as {\"schema_version\": 1, \"waivers\": [...]} or regenerate via `deslop waive`.",
            )],
        );
    };

    let mut waivers = Vec::new();
    let mut findings = Vec::new();
    for (idx, item) in items.iter().enumerate() {
        let entry_no = idx + 1;
        let Some(obj) = item.as_object() else {
            findings.push(waiver_error_finding(
                "CORE_TRIVIAL_WAIVER",
                rel_path,
                1,
                format!("Waiver entry #{entry_no} (1-based) in '{rel_path}' is not a JSON object."),
                "Each waiver must contain \"rule\", \"reason\", and \"added_at\" fields.",
            ));
            continue;
        };
        let rule = obj.get("rule").and_then(Value::as_str).unwrap_or("").trim();
        let reason = obj
            .get("reason")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        let added_at = obj
            .get("added_at")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        let file = obj
            .get("file")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);
        let expires_on = obj
            .get("expires_on")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);

        if rule.is_empty() {
            findings.push(waiver_error_finding(
                "CORE_TRIVIAL_WAIVER",
                rel_path,
                1,
                format!(
                    "Waiver entry #{entry_no} (1-based) in '{rel_path}' is missing a \"rule\" name."
                ),
                "Specify the exact rule ID being waived (for example, \"RUST_CLONE_DENSITY\").",
            ));
            continue;
        }
        if let Err(why) = validate_reason(reason) {
            findings.push(waiver_error_finding(
                "CORE_TRIVIAL_WAIVER",
                rel_path,
                1,
                format!("Waiver entry #{entry_no} (1-based) for rule '{rule}' was rejected: {why}"),
                "Replace the placeholder text with a concrete technical justification in .deslop/waivers.json.",
            ));
            continue;
        }
        if let Some(ref exp) = expires_on
            && check_expiry(exp, exp) == ExpiryCheck::InvalidDate
        {
            findings.push(waiver_error_finding(
                "CORE_INVALID_WAIVER_FILE",
                rel_path,
                1,
                format!("Waiver entry #{entry_no} (1-based) for rule '{rule}' has invalid expiration date '{exp}'."),
                "Use strict YYYY-MM-DD format for \"expires_on\" (for example, \"2026-12-31\").",
            ));
            continue;
        }

        waivers.push(Waiver {
            rule: rule.to_string(),
            reason: reason.to_string(),
            file,
            added_at: added_at.to_string(),
            expires_on,
        });
    }
    (waivers, findings)
}

/// Converts a single `Waiver` entry into a typed JSON object.
#[must_use]
pub fn waiver_to_json_value(w: &Waiver) -> Value {
    let mut obj = BTreeMap::new();
    obj.insert("rule".to_string(), Value::Str(w.rule.to_string()));
    obj.insert("reason".to_string(), Value::Str(w.reason.to_string()));
    if let Some(ref f) = w.file {
        obj.insert("file".to_string(), Value::Str(f.to_string()));
    }
    obj.insert("added_at".to_string(), Value::Str(w.added_at.to_string()));
    if let Some(ref exp) = w.expires_on {
        obj.insert("expires_on".to_string(), Value::Str(exp.to_string()));
    }
    Value::Object(obj)
}

pub(crate) fn serialize_waivers(waivers: &[Waiver]) -> String {
    let arr: Vec<Value> = waivers.iter().map(waiver_to_json_value).collect();

    let mut root = BTreeMap::new();
    root.insert("schema_version".to_string(), Value::Int(1));
    root.insert("waivers".to_string(), Value::Array(arr));
    to_json_string(&Value::Object(root), JsonStyle::Pretty)
}

fn waiver_error_finding(
    rule_id: &str,
    file: &str,
    line: usize,
    what: String,
    fix: &str,
) -> Finding {
    Finding {
        rule_id: rule_id.to_string(),
        lang: Lang::Agnostic,
        layer: Layer::StaticD0,
        severity: Severity::Error,
        file: file.to_string(),
        line,
        what,
        why: "Broken or unvalidated waiver entries would silently weaken verification guarantees."
            .to_string(),
        fix: fix.to_string(),
        snippet: String::new(),
    }
}
