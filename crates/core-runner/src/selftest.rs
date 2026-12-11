//! Live `deslop selftest` verification proving static rules and receipt diffs catch real defects.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use core_contract::types::{
    AuditSummary, CodeAssumptions, Lang, RuleProbe, Status, TestCounts, VerificationReceipt,
};
use core_receipt::diff::diff_receipts;
use serde_json::{Map, Value, json};

use crate::pack::LanguagePack;
use crate::runner::{CheckOptions, run_check};
use crate::selftest_fixtures::{PLANTED_FIXTURES, PlantedFixture};

static SELFTEST_SEQ: AtomicU64 = AtomicU64::new(0);

/// Controls whether `run_selftest` removes its temporary scratch directory after finishing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelftestKeepMode {
    /// Remove the scratch directory once all planted cases finish.
    Cleanup,
    /// Preserve the scratch directory on disk for manual inspection.
    Keep,
}

/// Outcome for a single planted broken+clean verification probe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelftestOutcome {
    /// Broken variant was caught by its exact expected check AND clean variant passed.
    Caught,
    /// Broken variant failed to trigger the expected check.
    Missed,
    /// Broken variant was caught, but the clean counterpart falsely triggered the check.
    FalsePositive,
}

impl SelftestOutcome {
    /// Stable lowercase label for JSON and human output.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Caught => "caught",
            Self::Missed => "missed",
            Self::FalsePositive => "false-positive",
        }
    }
}

/// Single row in a `deslop selftest` report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelftestRow {
    /// Stable test identifier.
    pub id: &'static str,
    /// Target language or subsystem.
    pub lang: &'static str,
    /// Expected rule ID or check name that must reject the broken fixture.
    pub expected_check: &'static str,
    /// Probe outcome.
    pub outcome: SelftestOutcome,
    /// Concise explanation of what happened.
    pub detail: String,
}

/// Complete report returned by `run_selftest`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelftestReport {
    /// True only when every planted row achieved `SelftestOutcome::Caught`.
    pub passed: bool,
    /// Total planted scenarios evaluated.
    pub total: usize,
    /// Number of scenarios caught cleanly.
    pub caught: usize,
    /// Number of scenarios that missed or false-fired.
    pub failed: usize,
    /// Preserved scratch path when `SelftestKeepMode::Keep` was requested.
    pub scratch_dir: Option<String>,
    /// Detailed per-scenario results.
    pub rows: Vec<SelftestRow>,
}

impl SelftestReport {
    /// Serializes this `selftest` report into a typed JSON object.
    #[must_use]
    pub fn to_json_value(&self) -> Value {
        let rows: Vec<Value> = self
            .rows
            .iter()
            .map(|r| {
                json!({
                    "id": r.id,
                    "lang": r.lang,
                    "expected_check": r.expected_check,
                    "outcome": r.outcome.as_str(),
                    "detail": r.detail,
                })
            })
            .collect();
        let mut obj = Map::new();
        obj.insert("passed".to_string(), json!(self.passed));
        obj.insert("total".to_string(), json!(self.total));
        obj.insert("caught".to_string(), json!(self.caught));
        obj.insert("failed".to_string(), json!(self.failed));
        if let Some(ref dir) = self.scratch_dir {
            obj.insert("scratch_dir".to_string(), json!(dir));
        }
        obj.insert("rows".to_string(), Value::Array(rows));
        Value::Object(obj)
    }

    /// Renders this `selftest` report as human-readable terminal text.
    #[must_use]
    pub fn render_human(&self) -> String {
        let mut out = format!(
            "=== deslop selftest: {} ({}/{} caught, {} failed) ===\n",
            if self.passed { "PASS" } else { "FAIL" },
            self.caught,
            self.total,
            self.failed
        );
        for row in &self.rows {
            out.push_str(&format!(
                "  [{:<14}] {:<26} ({}) — {}\n",
                row.outcome.as_str(),
                row.id,
                row.expected_check,
                row.detail
            ));
        }
        if let Some(ref dir) = self.scratch_dir {
            out.push_str(&format!("Scratch folder preserved at: {dir}\n"));
        }
        out
    }
}

/// Runs live planted-defect verification across static rules and receipt regression checks.
#[must_use]
pub fn run_selftest(packs: &[&dyn LanguagePack], keep: SelftestKeepMode) -> SelftestReport {
    let seq = SELFTEST_SEQ.fetch_add(1, Ordering::Relaxed);
    let scratch =
        std::env::temp_dir().join(format!("deslop-selftest-{}-{seq}", std::process::id()));
    let _ = fs::remove_dir_all(&scratch);
    let _ = fs::create_dir_all(&scratch);

    let mut rows = Vec::new();
    for fixture in PLANTED_FIXTURES {
        let pack_available =
            fixture.lang == Lang::Agnostic || packs.iter().any(|p| p.lang() == fixture.lang);
        if !pack_available {
            continue;
        }
        rows.push(run_planted_fixture(&scratch, fixture, packs));
    }
    for pack in packs {
        for probe in pack.rule_probes() {
            rows.push(run_pack_probe(&scratch, *pack, probe, packs));
        }
    }
    rows.push(run_receipt_regression_probe());
    rows.push(run_test_shrink_probe());

    let total = rows.len();
    let caught = rows
        .iter()
        .filter(|r| r.outcome == SelftestOutcome::Caught)
        .count();
    let failed = total.saturating_sub(caught);
    let passed = failed == 0;

    let scratch_dir = match keep {
        SelftestKeepMode::Keep => Some(scratch.display().to_string()),
        SelftestKeepMode::Cleanup => {
            let _ = fs::remove_dir_all(&scratch);
            None
        }
    };

    SelftestReport {
        passed,
        total,
        caught,
        failed,
        scratch_dir,
        rows,
    }
}

fn run_planted_fixture(
    scratch_root: &Path,
    fixture: &PlantedFixture,
    packs: &[&dyn LanguagePack],
) -> SelftestRow {
    let case_dir = scratch_root.join(fixture.id);
    let bad_dir = case_dir.join("broken");
    let good_dir = case_dir.join("clean");

    let bad_src_owned = if fixture.bad_src == "__DYNAMIC_SECRET__" {
        format!("const K: &str = \"{}{}\";\n", "ghp_", "abcdefghijklmnop")
    } else {
        fixture.bad_src.to_string()
    };

    if let Err(err) = write_fixture_tree(&bad_dir, fixture, &bad_src_owned)
        .and_then(|()| write_fixture_tree(&good_dir, fixture, fixture.good_src))
    {
        return SelftestRow {
            id: fixture.id,
            lang: fixture.lang.as_str(),
            expected_check: fixture.expected_rule,
            outcome: SelftestOutcome::Missed,
            detail: format!("Failed writing scratch fixture: {err}"),
        };
    }

    let mut opts = CheckOptions::default_now();
    if fixture.lang != Lang::Agnostic {
        opts.lang_filter = Some(fixture.lang);
    }

    evaluate_probe_pair(
        fixture.id,
        fixture.lang.as_str(),
        fixture.expected_rule,
        &bad_dir,
        &good_dir,
        &opts,
        packs,
    )
}

fn run_pack_probe(
    scratch_root: &Path,
    pack: &dyn LanguagePack,
    probe: &RuleProbe,
    packs: &[&dyn LanguagePack],
) -> SelftestRow {
    let case_dir = scratch_root.join(probe.rule_id);
    let bad_dir = case_dir.join("broken");
    let good_dir = case_dir.join("clean");
    let lang = pack.lang();
    if let Err(err) = write_probe_tree(&bad_dir, probe.bad_files)
        .and_then(|()| write_probe_tree(&good_dir, probe.good_files))
    {
        return SelftestRow {
            id: probe.rule_id,
            lang: lang.as_str(),
            expected_check: probe.rule_id,
            outcome: SelftestOutcome::Missed,
            detail: format!("Failed writing probe files: {err}"),
        };
    }

    let mut opts = CheckOptions::default_now();
    opts.lang_filter = Some(lang);
    evaluate_probe_pair(
        probe.rule_id,
        lang.as_str(),
        probe.rule_id,
        &bad_dir,
        &good_dir,
        &opts,
        packs,
    )
}

fn evaluate_probe_pair(
    id: &'static str,
    lang: &'static str,
    expected_rule: &'static str,
    bad_dir: &Path,
    good_dir: &Path,
    opts: &CheckOptions,
    packs: &[&dyn LanguagePack],
) -> SelftestRow {
    let bad_caught = match run_check(bad_dir, opts, packs) {
        Ok(rep) => rep.findings.iter().any(|f| f.rule_id == expected_rule),
        Err(err) => {
            return SelftestRow {
                id,
                lang,
                expected_check: expected_rule,
                outcome: SelftestOutcome::Missed,
                detail: format!("Check errored on broken fixture: {err}"),
            };
        }
    };
    if !bad_caught {
        return SelftestRow {
            id,
            lang,
            expected_check: expected_rule,
            outcome: SelftestOutcome::Missed,
            detail: format!("Broken fixture did not emit expected rule '{expected_rule}'."),
        };
    }
    let good_false_fired = match run_check(good_dir, opts, packs) {
        Ok(rep) => rep.findings.iter().any(|f| f.rule_id == expected_rule),
        Err(err) => {
            return SelftestRow {
                id,
                lang,
                expected_check: expected_rule,
                outcome: SelftestOutcome::FalsePositive,
                detail: format!("Check errored on clean fixture: {err}"),
            };
        }
    };
    if good_false_fired {
        return SelftestRow {
            id,
            lang,
            expected_check: expected_rule,
            outcome: SelftestOutcome::FalsePositive,
            detail: format!("Clean baseline falsely triggered '{expected_rule}'."),
        };
    }
    SelftestRow {
        id,
        lang,
        expected_check: expected_rule,
        outcome: SelftestOutcome::Caught,
        detail: "Broken variant rejected; clean baseline passed with 0 findings.".to_string(),
    }
}

fn write_probe_tree(dir: &Path, files: &[(&str, &str)]) -> Result<(), String> {
    for (rel, body) in files {
        let full = dir.join(rel);
        if let Some(p) = full.parent() {
            fs::create_dir_all(p).map_err(|e| e.to_string())?;
        }
        fs::write(&full, body).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn write_fixture_tree(
    dir: &Path,
    fixture: &PlantedFixture,
    source_body: &str,
) -> Result<(), String> {
    if let Some((manifest_rel, manifest_body)) = fixture.manifest {
        let m_path = dir.join(manifest_rel);
        if let Some(p) = m_path.parent() {
            fs::create_dir_all(p).map_err(|e| e.to_string())?;
        }
        fs::write(&m_path, manifest_body).map_err(|e| e.to_string())?;
    }
    let src_path = dir.join(fixture.rel_file);
    if let Some(p) = src_path.parent() {
        fs::create_dir_all(p).map_err(|e| e.to_string())?;
    }
    fs::write(&src_path, source_body).map_err(|e| e.to_string())?;
    Ok(())
}

fn run_receipt_regression_probe() -> SelftestRow {
    let base = sample_receipt(ReceiptTaintState::Clean, 0, TestCounts::default());
    let tainted_head = sample_receipt(ReceiptTaintState::Tainted, 1, TestCounts::default());
    let regressed_diff = diff_receipts(&base, &tainted_head);
    let clean_diff = diff_receipts(&base, &base);
    probe_diff_pair(
        "receipt-taint-regression",
        &regressed_diff,
        &clean_diff,
        "Tainted/unsafe head rejected; identical clean head passed.",
        "diff_receipts failed to block tainted/unsafe regression.",
    )
}

fn run_test_shrink_probe() -> SelftestRow {
    let base = sample_receipt(
        ReceiptTaintState::Clean,
        0,
        TestCounts {
            passed: 20,
            ignored: 0,
        },
    );
    let shrunk = sample_receipt(
        ReceiptTaintState::Clean,
        0,
        TestCounts {
            passed: 15,
            ignored: 1,
        },
    );
    let regressed_diff = diff_receipts(&base, &shrunk);
    let clean_diff = diff_receipts(&base, &base);
    probe_diff_pair(
        "receipt-test-shrink-regression",
        &regressed_diff,
        &clean_diff,
        "Shrunk passing test count and added #[ignore] rejected; stable counts passed.",
        "diff_receipts failed to block deleted/ignored tests.",
    )
}

fn probe_diff_pair(
    id: &'static str,
    bad: &core_receipt::diff::ReceiptDiff,
    good: &core_receipt::diff::ReceiptDiff,
    ok_msg: &str,
    miss_msg: &str,
) -> SelftestRow {
    let (outcome, detail) = if !bad.regressed {
        (SelftestOutcome::Missed, miss_msg.to_string())
    } else if good.regressed {
        (
            SelftestOutcome::FalsePositive,
            "diff_receipts falsely flagged identical clean receipts.".to_string(),
        )
    } else {
        (SelftestOutcome::Caught, ok_msg.to_string())
    };
    SelftestRow {
        id,
        lang: "receipt",
        expected_check: "diff_receipts",
        outcome,
        detail,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ReceiptTaintState {
    Clean,
    Tainted,
}

fn sample_receipt(
    state: ReceiptTaintState,
    unsafe_blocks: usize,
    tests: TestCounts,
) -> VerificationReceipt {
    let tainted = state == ReceiptTaintState::Tainted;
    VerificationReceipt {
        schema_version: 1,
        generated_at: "2026-12-10T00:00:00Z".to_string(),
        git_head: Some("0000000".to_string()),
        git_dirty: false,
        toolchain_versions: BTreeMap::new(),
        lockfile_hashes: BTreeMap::new(),
        status: Status::Pass,
        tainted,
        taint_reasons: if tainted {
            vec!["Optional check skipped".to_string()]
        } else {
            Vec::new()
        },
        verified_steps: vec!["static_audit".to_string()],
        failed_steps: Vec::new(),
        degraded_steps: Vec::new(),
        skipped_steps: Vec::new(),
        assumptions: CodeAssumptions {
            unsafe_blocks,
            ..CodeAssumptions::default()
        },
        audit: AuditSummary::default(),
        tests,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selftest_catches_core_and_receipt_defects() {
        let rep = run_selftest(&[], SelftestKeepMode::Cleanup);
        assert!(rep.passed, "expected selftest pass, got: {:?}", rep.rows);
        assert_eq!(rep.total, 4);
        assert!(rep.scratch_dir.is_none());
    }
}
