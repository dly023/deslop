//! Monotonic technical-debt ratchets with stale-path detection and missing-tool guards.

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;
use serde_json::{Value, json};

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

#[derive(Deserialize)]
struct RawBaseline {
    #[serde(default)]
    schema_version: u32,
    counts: Option<BTreeMap<String, BTreeMap<String, usize>>>,
}

/// Parses a `RatchetBaseline` from JSON text.
///
/// # Errors
/// Returns a plain-language message if the JSON shape is malformed.
pub fn parse_baseline_json(raw: &str) -> Result<RatchetBaseline, String> {
    let val: Value = serde_json::from_str(raw).map_err(|err| {
        format!(
            "Debt baseline (.deslop/baseline.json) has invalid JSON syntax: {err}. Expected format: {{\"schema_version\": 1, \"counts\": {{\"RULE_ID\": {{\"path/to/file\": 1}}}}}}."
        )
    })?;
    if !val.is_object() {
        return Err("Debt baseline (.deslop/baseline.json) must be a JSON object with a \"counts\" map. Expected format: {\"schema_version\": 1, \"counts\": {\"RULE_ID\": {\"path/to/file\": 1}}}.".to_string());
    }
    let parsed: RawBaseline = serde_json::from_value(val).map_err(|err| {
        format!(
            "Debt baseline (.deslop/baseline.json) has invalid entries: {err}. Expected format: {{\"schema_version\": 1, \"counts\": {{\"RULE_ID\": {{\"path/to/file\": 1}}}}}}."
        )
    })?;
    let counts = parsed.counts.ok_or_else(|| {
        "Debt baseline (.deslop/baseline.json) is missing the \"counts\" object. Expected format: {\"schema_version\": 1, \"counts\": {\"RULE_ID\": {\"path/to/file\": 1}}}.".to_string()
    })?;

    Ok(RatchetBaseline {
        schema_version: if parsed.schema_version == 0 {
            1
        } else {
            parsed.schema_version
        },
        counts,
    })
}

/// Serializes `RatchetBaseline` to pretty deterministic JSON.
#[must_use]
pub fn serialize_baseline_json(baseline: &RatchetBaseline) -> String {
    let root = json!({
        "schema_version": 1,
        "counts": baseline.counts,
    });
    format!("{root:#}\n")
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

    #[test]
    fn ratchet_distinguishes_equal_from_regression_and_checks_suspect_drop_conjunction() {
        let baseline = RatchetBaseline {
            schema_version: 1,
            counts: BTreeMap::from([
                (
                    "RUST_PROD_UNWRAP".to_string(),
                    BTreeMap::from([
                        ("src/equal.rs".to_string(), 2),
                        ("src/zero.rs".to_string(), 0),
                        ("src/degraded_small.rs".to_string(), 2),
                    ]),
                ),
                (
                    "RUST_CLONE_HEAVY".to_string(),
                    BTreeMap::from([("src/clean_big.rs".to_string(), 3)]),
                ),
            ]),
        };
        let existing = BTreeSet::from([
            "src/equal.rs".to_string(),
            "src/zero.rs".to_string(),
            "src/degraded_small.rs".to_string(),
            "src/clean_big.rs".to_string(),
        ]);
        let degraded = BTreeSet::from(["RUST_PROD_UNWRAP".to_string()]);
        let current = BTreeMap::from([(
            "RUST_PROD_UNWRAP".to_string(),
            BTreeMap::from([
                ("src/equal.rs".to_string(), 2),
                ("src/zero.rs".to_string(), 0),
                ("src/degraded_small.rs".to_string(), 0),
            ]),
        )]);

        let ok = evaluate_ratchet(&baseline, &current, &existing, &degraded);
        assert!(!ok.failed);
        assert!(ok.regressions.is_empty());
        assert!(ok.warnings.is_empty());
        assert_eq!(
            ok.graduated_to_zero,
            vec![
                (
                    "RUST_CLONE_HEAVY".to_string(),
                    "src/clean_big.rs".to_string()
                ),
                (
                    "RUST_PROD_UNWRAP".to_string(),
                    "src/degraded_small.rs".to_string()
                ),
            ]
        );

        let mut regressed = current;
        regressed
            .get_mut("RUST_PROD_UNWRAP")
            .unwrap()
            .insert("src/equal.rs".to_string(), 3);
        let fail = evaluate_ratchet(&baseline, &regressed, &existing, &degraded);
        assert!(fail.failed);
        assert_eq!(fail.regressions.len(), 1);
    }

    #[test]
    fn baseline_json_roundtrip_defaults_schema_version_and_rejects_bad_shapes() {
        let baseline = RatchetBaseline {
            schema_version: 1,
            counts: BTreeMap::from([(
                "RUST_PROD_UNWRAP".to_string(),
                BTreeMap::from([("src/lib.rs".to_string(), 2)]),
            )]),
        };
        let json = serialize_baseline_json(&baseline);
        let parsed = parse_baseline_json(&json).unwrap();
        assert_eq!(parsed, baseline);

        let zero_ver = parse_baseline_json(r#"{"schema_version": 0, "counts": {}}"#).unwrap();
        assert_eq!(zero_ver.schema_version, 1);

        let v2 = parse_baseline_json(r#"{"schema_version": 2, "counts": {}}"#).unwrap();
        assert_eq!(v2.schema_version, 2);

        assert!(parse_baseline_json("[]").is_err());
        assert!(parse_baseline_json("not json").is_err());
        assert!(parse_baseline_json(r#"{"schema_version": 1}"#).is_err());
    }
}
