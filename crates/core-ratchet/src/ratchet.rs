//! Monotonic technical-debt ratchets with stale-path detection and missing-tool guards.

use std::collections::{BTreeMap, BTreeSet};

use core_contract::json::{JsonStyle, Value, int_from_usize, parse_json, to_json_string};

const SUSPECT_DROP_THRESHOLD: usize = 3;

/// Per-rule, per-file maximum permitted finding counts (`rule_id -> { rel_path -> max_count }`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RatchetBaseline {
    /// Baseline format version (`1`).
    pub schema_version: u32,
    /// Legacy count limits per rule and file.
    pub counts: BTreeMap<String, BTreeMap<String, usize>>,
}

/// Outcome of comparing current findings against a ratchet baseline.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RatchetReport {
    /// True if any count exceeded baseline or any baseline path vanished without cleanup.
    pub failed: bool,
    /// Human-readable failure descriptions with exact fix guidance.
    pub regressions: Vec<String>,
    /// File entries that dropped to zero and can be permanently tightened out of the baseline.
    pub graduated_to_zero: Vec<(String, String)>,
    /// Suspect-detector warnings where a skipped/degraded rule dropped from >=3 to 0.
    pub warnings: Vec<String>,
}

/// Evaluates `current_counts` (`rule_id -> { rel_path -> count }`) against `baseline`.
#[must_use]
pub fn evaluate_ratchet(
    baseline: &RatchetBaseline,
    current_counts: &BTreeMap<String, BTreeMap<String, usize>>,
    existing_files: &BTreeSet<String>,
    degraded_or_skipped_rules: &BTreeSet<String>,
) -> RatchetReport {
    let mut report = RatchetReport::default();

    for (rule, file_map) in &baseline.counts {
        for (file, &limit) in file_map {
            if !existing_files.contains(file) {
                report.failed = true;
                report.regressions.push(format!(
                    "Debt baseline (.deslop/baseline.json) references missing file '{file}' under rule '{rule}'. Remove this stale entry from .deslop/baseline.json (or restore the file) so dead entries cannot silently mask future files."
                ));
                continue;
            }
            let current = current_counts
                .get(rule)
                .and_then(|m| m.get(file))
                .copied()
                .unwrap_or(0);

            if current > limit {
                report.failed = true;
                report.regressions.push(format!(
                    "Rule '{rule}' regressed in '{file}': allowed at most {limit} legacy findings, found {current}. Remove the newly added {} violation(s) instead of raising the baseline.",
                    current - limit
                ));
            } else if current == 0 && limit > 0 {
                if degraded_or_skipped_rules.contains(rule) && limit >= SUSPECT_DROP_THRESHOLD {
                    report.warnings.push(format!(
                        "Rule '{rule}' dropped from {limit} to 0 in '{file}' while marked skipped or degraded (missing tool). Refusing to lower the baseline to 0 until the check actually runs — install missing tools shown by `deslop doctor` and re-run without `--skip`."
                    ));
                } else {
                    report.graduated_to_zero.push((rule.clone(), file.clone()));
                }
            }
        }
    }

    for (rule, file_map) in current_counts {
        for (file, &count) in file_map {
            if count == 0 {
                continue;
            }
            let in_baseline = baseline
                .counts
                .get(rule)
                .and_then(|m| m.get(file))
                .is_some();
            if !in_baseline {
                report.failed = true;
                report.regressions.push(format!(
                    "New violation(s) of rule '{rule}' in '{file}' ({count} found, file has 0 legacy allowance). Fix the violation instead of adding new ratchet debt."
                ));
            }
        }
    }

    report
}

/// Produces a tightened baseline removing graduated zero entries.
#[must_use]
pub fn tighten_baseline(
    baseline: &RatchetBaseline,
    current_counts: &BTreeMap<String, BTreeMap<String, usize>>,
) -> RatchetBaseline {
    let mut next = BTreeMap::new();
    for (rule, file_map) in &baseline.counts {
        let mut kept = BTreeMap::new();
        for (file, &limit) in file_map {
            let cur = current_counts
                .get(rule)
                .and_then(|m| m.get(file))
                .copied()
                .unwrap_or(0);
            let tightened = cur.min(limit);
            if tightened > 0 {
                kept.insert(file.clone(), tightened);
            }
        }
        if !kept.is_empty() {
            next.insert(rule.clone(), kept);
        }
    }
    RatchetBaseline {
        schema_version: baseline.schema_version,
        counts: next,
    }
}

/// Parses a `RatchetBaseline` from JSON text.
///
/// # Errors
/// Returns a plain-language message if the JSON shape is malformed.
pub fn parse_baseline_json(raw: &str) -> Result<RatchetBaseline, String> {
    let Value::Object(mut obj) = parse_json(raw)? else {
        return Err("Debt baseline (.deslop/baseline.json) must be a JSON object with a \"counts\" map. Expected format: {\"schema_version\": 1, \"counts\": {\"RULE_ID\": {\"path/to/file\": 1}}}.".to_string());
    };
    let Some(Value::Object(counts_obj)) = obj.remove("counts") else {
        return Err("Debt baseline (.deslop/baseline.json) is missing the \"counts\" object. Expected format: {\"schema_version\": 1, \"counts\": {\"RULE_ID\": {\"path/to/file\": 1}}}.".to_string());
    };

    let mut counts = BTreeMap::new();
    for (rule, file_val) in counts_obj {
        let Value::Object(files) = file_val else {
            return Err(format!(
                "Debt baseline entry in .deslop/baseline.json for rule '{rule}' must map file paths to integer limits. Expected format: {{\"schema_version\": 1, \"counts\": {{\"{rule}\": {{\"path/to/file\": 1}}}}}}."
            ));
        };
        let mut parsed_files = BTreeMap::new();
        for (file, limit_val) in files {
            let limit = limit_val.as_usize().ok_or_else(|| {
                format!("Debt baseline limit in .deslop/baseline.json for '{rule}' in '{file}' must be a non-negative integer.")
            })?;
            parsed_files.insert(file, limit);
        }
        counts.insert(rule, parsed_files);
    }

    Ok(RatchetBaseline {
        schema_version: 1,
        counts,
    })
}

/// Serializes `RatchetBaseline` to pretty deterministic JSON.
#[must_use]
pub fn serialize_baseline_json(baseline: &RatchetBaseline) -> String {
    let mut rules_map = BTreeMap::new();
    for (rule, files) in &baseline.counts {
        let mut files_map = BTreeMap::new();
        for (file, &limit) in files {
            files_map.insert(file.clone(), int_from_usize(limit));
        }
        rules_map.insert(rule.clone(), Value::Object(files_map));
    }
    let mut root = BTreeMap::new();
    root.insert("schema_version".to_string(), Value::Int(1));
    root.insert("counts".to_string(), Value::Object(rules_map));
    to_json_string(&Value::Object(root), JsonStyle::Pretty)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ratchet_blocks_growth_stale_paths_and_graduated_drop_when_degraded() {
        let baseline = RatchetBaseline {
            schema_version: 1,
            counts: BTreeMap::from([(
                "RUST_PROD_UNWRAP".to_string(),
                BTreeMap::from([
                    ("src/legacy.rs".to_string(), 4),
                    ("src/missing.rs".to_string(), 1),
                ]),
            )]),
        };
        let existing = BTreeSet::from(["src/legacy.rs".to_string(), "src/new.rs".to_string()]);
        let degraded = BTreeSet::from(["RUST_PROD_UNWRAP".to_string()]);
        let current = BTreeMap::from([(
            "RUST_PROD_UNWRAP".to_string(),
            BTreeMap::from([
                ("src/legacy.rs".to_string(), 0),
                ("src/new.rs".to_string(), 1),
            ]),
        )]);
        let report = evaluate_ratchet(&baseline, &current, &existing, &degraded);
        assert!(report.failed);
        assert_eq!(report.regressions.len(), 2);
        assert_eq!(report.warnings.len(), 1);
        assert!(report.graduated_to_zero.is_empty());
    }

    #[test]
    fn ratchet_tightens_cleaned_files_to_zero() {
        let baseline = RatchetBaseline {
            schema_version: 1,
            counts: BTreeMap::from([(
                "RUST_PROD_UNWRAP".to_string(),
                BTreeMap::from([("src/a.rs".to_string(), 3), ("src/b.rs".to_string(), 2)]),
            )]),
        };
        let current = BTreeMap::from([(
            "RUST_PROD_UNWRAP".to_string(),
            BTreeMap::from([("src/a.rs".to_string(), 1), ("src/b.rs".to_string(), 0)]),
        )]);
        let existing = BTreeSet::from(["src/a.rs".to_string(), "src/b.rs".to_string()]);
        let report = evaluate_ratchet(&baseline, &current, &existing, &BTreeSet::new());
        assert!(!report.failed);
        assert_eq!(
            report.graduated_to_zero,
            vec![("RUST_PROD_UNWRAP".to_string(), "src/b.rs".to_string())]
        );
        let tightened = tighten_baseline(&baseline, &current);
        assert_eq!(tightened.counts["RUST_PROD_UNWRAP"]["src/a.rs"], 1);
        assert!(!tightened.counts["RUST_PROD_UNWRAP"].contains_key("src/b.rs"));
    }
}
