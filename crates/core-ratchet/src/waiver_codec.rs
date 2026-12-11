//! Waiver file loading, schema validation, and JSON serialization helpers.

use std::fs;
use std::path::Path;

use core_contract::time::{ExpiryCheck, check_expiry};
use core_contract::types::{Finding, Lang, Layer, Severity, Waiver};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::reason::validate_reason;

#[derive(Deserialize)]
struct RawWaiver {
    #[serde(default)]
    rule: String,
    #[serde(default)]
    reason: String,
    #[serde(default)]
    added_at: String,
    #[serde(default)]
    file: Option<String>,
    #[serde(default)]
    expires_on: Option<String>,
}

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
    let parsed: Value = match serde_json::from_str(raw) {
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
        if !item.is_object() {
            findings.push(waiver_error_finding(
                "CORE_TRIVIAL_WAIVER",
                rel_path,
                1,
                format!("Waiver entry #{entry_no} (1-based) in '{rel_path}' is not a JSON object."),
                "Each waiver must contain \"rule\", \"reason\", and \"added_at\" fields.",
            ));
            continue;
        }
        let Ok(raw_entry) = serde_json::from_value::<RawWaiver>(item.clone()) else {
            findings.push(waiver_error_finding(
                "CORE_TRIVIAL_WAIVER",
                rel_path,
                1,
                format!("Waiver entry #{entry_no} (1-based) in '{rel_path}' has non-string fields."),
                "Each waiver field (`rule`, `reason`, `added_at`, `file`, `expires_on`) must be a string.",
            ));
            continue;
        };

        let rule = raw_entry.rule.trim();
        let reason = raw_entry.reason.trim();
        let added_at = raw_entry.added_at.trim();
        let file = raw_entry
            .file
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);
        let expires_on = raw_entry
            .expires_on
            .as_deref()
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
    let mut obj = Map::new();
    obj.insert("rule".to_string(), json!(w.rule));
    obj.insert("reason".to_string(), json!(w.reason));
    if let Some(ref f) = w.file {
        obj.insert("file".to_string(), json!(f));
    }
    obj.insert("added_at".to_string(), json!(w.added_at));
    if let Some(ref exp) = w.expires_on {
        obj.insert("expires_on".to_string(), json!(exp));
    }
    Value::Object(obj)
}

pub(crate) fn serialize_waivers(waivers: &[Waiver]) -> String {
    let arr: Vec<Value> = waivers.iter().map(waiver_to_json_value).collect();
    let root = json!({
        "schema_version": 1,
        "waivers": arr,
    });
    format!("{root:#}\n")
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_waivers_json_normalizes_file_and_reports_one_based_entry_index() {
        let ok_json = r#"{
          "schema_version": 1,
          "waivers": [
            {
              "rule": "RUST_PROD_UNWRAP",
              "reason": "Legacy parser boundary validated at startup",
              "file": " src/lib.rs ",
              "added_at": "2026-01-01T00:00:00Z"
            },
            {
              "rule": "RUST_PROD_EXPECT",
              "reason": "Compile-time regex constant verified by unit tests",
              "file": "   ",
              "added_at": "2026-01-01T00:00:00Z"
            }
          ]
        }"#;
        let (waivers, errs) = parse_waivers_json(ok_json, ".deslop/waivers.json");
        assert!(errs.is_empty());
        assert_eq!(waivers.len(), 2);
        assert_eq!(waivers[0].file.as_deref(), Some("src/lib.rs"));
        assert_eq!(waivers[1].file, None);

        let bad_json = r#"{"schema_version": 1, "waivers": [123]}"#;
        let (bad_waivers, bad_errs) = parse_waivers_json(bad_json, ".deslop/waivers.json");
        assert!(bad_waivers.is_empty());
        assert_eq!(bad_errs.len(), 1);
        assert!(bad_errs[0].what.contains("#1"), "got: {}", bad_errs[0].what);
    }
}
