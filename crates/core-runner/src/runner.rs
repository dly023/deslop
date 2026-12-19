//! Top-level workflows for `check`, `gate`, `doctor`, and `init`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Instant;

use core_contract::config::load_repo_config;
use core_contract::time::{now_utc_iso8601, today_ymd};
use core_contract::types::{
    AuditSummary, CodeAssumptions, Finding, Lang, Layer, Phase, RepoConfig, Severity, Status,
    StepResult, VerificationReceipt,
};
use core_io::atomic_write;
use core_ratchet::waiver::{apply_waivers, load_project_waivers};
use core_receipt::builder::{GitDirtyState, ReceiptInput, build_receipt, receipt_to_json};
use core_scanner::rules::scan_core_filtered;
use core_scanner::walker::{ScannedFile, git_changed_files, git_head_and_dirty};
use core_scanner::workspace_roots::WorkspaceSnapshot;

use crate::doctor_init::select_packs_in_snapshot;
pub use crate::doctor_init::{ApplyMode, run_doctor, run_init};
use crate::pack::{FailFastMode, GateContext, LanguagePack, ScanContext};
use crate::step_exec::{
    evaluate_optional_baseline, run_gha_zizmor_step_timed, snapshot_has_gha_workflows,
};

/// Scope filter controlling whether all workspace files or only uncommitted changes are scanned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScanScope {
    /// Scan all tracked/unignored files in the repository.
    FullRepo,
    /// Scan only modified and untracked files from `git status --porcelain`.
    ChangedOnly,
}

/// Options controlling `deslop check`.
#[derive(Debug, Clone)]
pub struct CheckOptions {
    /// Scan whole workspace or changed files only.
    pub scope: ScanScope,
    /// Optional language filter (`None` enables all detected/configured packs).
    pub lang_filter: Option<Lang>,
    /// Today's `YYYY-MM-DD` date (injected explicitly for deterministic tests).
    pub today_ymd: String,
}

impl CheckOptions {
    /// Builds default check options using the current UTC date.
    #[must_use]
    pub fn default_now() -> Self {
        Self {
            scope: ScanScope::FullRepo,
            lang_filter: None,
            today_ymd: today_ymd(),
        }
    }
}

/// Complete output from `deslop check`.
#[derive(Debug, Clone)]
pub struct CheckReport {
    /// Active findings after applying valid waivers.
    pub findings: Vec<Finding>,
    /// Aggregate summary counts and score.
    pub summary: AuditSummary,
    /// Escape hatches collected across active packs.
    pub assumptions: CodeAssumptions,
}

/// Options controlling `deslop gate`.
#[derive(Debug, Clone)]
pub struct GateOptions {
    /// Target verification phase (`PreCommit` stops after static D0; `PostBuild`/`PrePr` also run D1).
    pub phase: Phase,
    /// Optional language filter.
    pub lang_filter: Option<Lang>,
    /// Steps skipped via `--skip`.
    pub skip_steps: Vec<String>,
    /// Whether to stop running subsequent steps after a failure.
    pub fail_fast: FailFastMode,
    /// Optional path where `receipt.json` should be written atomically.
    pub receipt_path: Option<String>,
    /// Today's UTC date string (`YYYY-MM-DD`).
    pub today_ymd: String,
    /// Timestamp (`YYYY-MM-DDTHH:MM:SSZ`) for receipt creation.
    pub generated_at: String,
}

impl GateOptions {
    /// Builds default gate options using current UTC time.
    #[must_use]
    pub fn default_now(phase: Phase) -> Self {
        Self {
            phase,
            lang_filter: None,
            skip_steps: Vec::new(),
            fail_fast: FailFastMode::RunAll,
            receipt_path: None,
            today_ymd: today_ymd(),
            generated_at: now_utc_iso8601(),
        }
    }
}

/// Complete output from `deslop gate`.
#[derive(Debug, Clone)]
pub struct GateReport {
    /// Static check findings.
    pub check: CheckReport,
    /// Executed step outcomes.
    pub steps: Vec<StepResult>,
    /// Resulting verification receipt.
    pub receipt: VerificationReceipt,
}

/// Runs fast deterministic static D0 checks across `core-scanner` and matching language packs.
///
/// # Errors
/// Returns a self-explanatory message if `deslop.toml` or `.deslop/baseline.json` is malformed.
pub fn run_check(
    root: &Path,
    opts: &CheckOptions,
    packs: &[&dyn LanguagePack],
) -> Result<CheckReport, String> {
    let config = load_repo_config(root)?;
    let snapshot = WorkspaceSnapshot::discover(root, &config);
    run_check_with_snapshot(root, &config, &snapshot, opts, packs)
}

fn run_check_with_snapshot(
    root: &Path,
    config: &RepoConfig,
    snapshot: &WorkspaceSnapshot,
    opts: &CheckOptions,
    packs: &[&dyn LanguagePack],
) -> Result<CheckReport, String> {
    let start = Instant::now();
    let all_files = snapshot.files().to_vec();
    let existing_files: BTreeSet<String> = all_files.iter().map(|f| f.rel_path.clone()).collect();

    let files_to_scan = select_files(root, opts.scope, all_files);
    let enabled_packs =
        select_packs_in_snapshot(root, config, Some(snapshot), opts.lang_filter, packs);

    let core_out = scan_core_filtered(root, &files_to_scan, config, opts.lang_filter);
    let mut raw_findings = core_out.findings;
    let ctx = ScanContext {
        root,
        files: &files_to_scan,
        config,
    };

    let disabled: BTreeSet<&str> = config.disabled_rules.iter().map(String::as_str).collect();
    let mut assumptions = CodeAssumptions::default();

    for pack in &enabled_packs {
        let scan = pack.scan_static(&ctx);
        raw_findings.extend(
            scan.findings
                .into_iter()
                .filter(|f| !disabled.contains(f.rule_id.as_str())),
        );
        assumptions.allow_attributes += scan.assumptions.allow_attributes;
        assumptions.unsafe_blocks += scan.assumptions.unsafe_blocks;
        assumptions.ffi_externs += scan.assumptions.ffi_externs;
        assumptions.inline_asm += scan.assumptions.inline_asm;
        for (cap, count) in scan.assumptions.capabilities {
            if count > 0 {
                let entry = assumptions.capabilities.entry(cap).or_insert(0);
                *entry = entry.saturating_add(count);
            }
        }
    }

    let (project_waivers, mut waiver_file_findings) = load_project_waivers(root);
    let waiver_outcome = apply_waivers(
        raw_findings,
        &project_waivers,
        &core_out.inline_waivers,
        &existing_files,
        &opts.today_ymd,
    );

    waiver_file_findings.extend(waiver_outcome.active_findings);
    let mut findings = waiver_file_findings;

    let ratchet_regressions = evaluate_optional_baseline(root, &findings, &existing_files)?;
    for reg in ratchet_regressions {
        findings.push(Finding {
            rule_id: "CORE_RATCHET_REGRESSION".to_string(),
            lang: Lang::Agnostic,
            layer: Layer::StaticD0,
            severity: Severity::Error,
            file: ".deslop/baseline.json".to_string(),
            line: 1,
            what: reg,
            why: "Debt ratchets prevent legacy violations from creeping back upward.".to_string(),
            fix: "Fix the newly introduced violation instead of raising the baseline.".to_string(),
            snippet: String::new(),
        });
    }

    findings.sort_by(|a, b| {
        a.severity
            .cmp(&b.severity)
            .then_with(|| a.file.cmp(&b.file))
            .then_with(|| a.line.cmp(&b.line))
            .then_with(|| a.rule_id.cmp(&b.rule_id))
    });

    let errors = findings
        .iter()
        .filter(|f| f.severity == Severity::Error)
        .count();
    let warnings = findings
        .iter()
        .filter(|f| f.severity == Severity::Warning)
        .count();
    let penalty = errors
        .saturating_mul(15)
        .saturating_add(warnings.saturating_mul(5));
    let score = 100u32.saturating_sub(u32::try_from(penalty).unwrap_or(100));

    assumptions.waived_count = waiver_outcome.waived_count;
    assumptions.expired_waivers = waiver_outcome.expired_waivers;
    assumptions.project_waivers = waiver_outcome.active_project_waiver_labels;

    let duration_ms = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
    let summary = AuditSummary {
        files_scanned: files_to_scan.len(),
        errors,
        warnings,
        waived_count: waiver_outcome.waived_count,
        stale_waivers: waiver_outcome.stale_waivers,
        score,
        duration_ms,
    };

    Ok(CheckReport {
        findings,
        summary,
        assumptions,
    })
}

/// Runs the staged verification gate and writes `.deslop/receipt.json` if requested.
///
/// # Errors
/// Returns a clear error message if repository configuration fails or writing the receipt fails.
pub fn run_gate(
    root: &Path,
    opts: GateOptions,
    packs: &[&dyn LanguagePack],
) -> Result<GateReport, String> {
    let config = load_repo_config(root)?;
    let snapshot = WorkspaceSnapshot::discover(root, &config);
    let check_opts = CheckOptions {
        scope: ScanScope::FullRepo,
        lang_filter: opts.lang_filter,
        today_ymd: opts.today_ymd,
    };
    let check = run_check_with_snapshot(root, &config, &snapshot, &check_opts, packs)?;
    let enabled_packs =
        select_packs_in_snapshot(root, &config, Some(&snapshot), opts.lang_filter, packs);

    let mut steps = Vec::new();
    let static_skipped = opts.skip_steps.iter().any(|s| s == "static_audit");
    if !static_skipped {
        let status = if check.summary.errors > 0 {
            Status::Fail
        } else {
            Status::Pass
        };
        steps.push(StepResult {
            name: "static_audit".to_string(),
            layer: Layer::StaticD0,
            status,
            duration_ms: check.summary.duration_ms,
            summary: format!(
                "{} error(s), {} warning(s) across {} files (score {}/100)",
                check.summary.errors,
                check.summary.warnings,
                check.summary.files_scanned,
                check.summary.score
            ),
            details: Vec::new(),
            test_counts: None,
        });
    }

    let mut failed_already = steps.iter().any(|s| s.status == Status::Fail);
    if opts.phase != Phase::PreCommit
        && !(opts.fail_fast == FailFastMode::StopOnFailure && failed_already)
    {
        let gate_ctx = GateContext {
            root,
            phase: opts.phase,
            skip_steps: &opts.skip_steps,
            fail_fast: opts.fail_fast,
            config: &config,
            snapshot: Some(&snapshot),
        };
        for pack in &enabled_packs {
            if opts.fail_fast == FailFastMode::StopOnFailure && failed_already {
                break;
            }
            let pack_steps = pack.run_build_steps(&gate_ctx);
            if pack_steps.iter().any(|s| s.status == Status::Fail) {
                failed_already = true;
            }
            steps.extend(pack_steps);
        }
        if opts.phase == Phase::PrePr
            && !(opts.fail_fast == FailFastMode::StopOnFailure && failed_already)
            && !opts.skip_steps.iter().any(|s| s == "gha_zizmor")
            && snapshot_has_gha_workflows(&snapshot)
        {
            steps.push(run_gha_zizmor_step_timed(root, config.gate_timeout_ms));
        }
    }

    let (git_head, dirty_flag) = git_head_and_dirty(root);
    let git_dirty = if dirty_flag {
        GitDirtyState::Dirty
    } else {
        GitDirtyState::Clean
    };

    let mut toolchain_versions = BTreeMap::new();
    let mut lockfile_hashes = BTreeMap::new();
    for pack in &enabled_packs {
        let (tools, locks) = pack.collect_provenance_in_snapshot(root, &snapshot);
        toolchain_versions.extend(tools);
        lockfile_hashes.extend(locks);
    }

    let receipt = build_receipt(ReceiptInput {
        generated_at: opts.generated_at,
        git_head,
        git_dirty,
        toolchain_versions,
        lockfile_hashes,
        steps: steps.clone(),
        skipped_steps: opts.skip_steps,
        assumptions: check.assumptions.clone(),
        audit: check.summary.clone(),
    });

    if let Some(ref rel_or_abs) = opts.receipt_path {
        let target = root.join(rel_or_abs);
        let json = receipt_to_json(&receipt)?;
        atomic_write(&target, json.as_bytes()).map_err(|err| {
            format!(
                "Verification finished, but writing receipt to '{}' failed: {err}.",
                target.display()
            )
        })?;
    }

    Ok(GateReport {
        check,
        steps,
        receipt,
    })
}

fn select_files(root: &Path, scope: ScanScope, all: Vec<ScannedFile>) -> Vec<ScannedFile> {
    if scope == ScanScope::FullRepo {
        return all;
    }
    let Some(changed) = git_changed_files(root) else {
        return all;
    };
    all.into_iter()
        .filter(|f| changed.contains(&f.rel_path) || f.is_manifest)
        .collect()
}
