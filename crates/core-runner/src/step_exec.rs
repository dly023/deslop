//! Shared bounded subprocess step execution and multi-root `--skip` matching for `deslop gate`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use core_contract::types::{DEFAULT_GATE_TIMEOUT_MS, Layer, Status, StepResult};
use core_io::{CommandOutput, probe_tool, run_command_bounded_env};
use core_ratchet::ratchet::{evaluate_ratchet, parse_baseline_json};
use core_scanner::workspace_roots::WorkspaceSnapshot;

/// Standard timeout applied to individual build/lint/test gate steps (3 minutes).
pub const GATE_STEP_TIMEOUT_MS: u64 = DEFAULT_GATE_TIMEOUT_MS;

/// Returns `true` when `skip_steps` matches either the bare step name or the monorepo-qualified name.
#[must_use]
pub fn should_skip_step(skip_steps: &[String], base_name: &str, qualified_name: &str) -> bool {
    skip_steps
        .iter()
        .any(|s| s == base_name || s == qualified_name)
}

/// Qualifies `base_name` with `(sub_prefix)` when running inside a nested monorepo root.
#[must_use]
pub fn qualify_step_name(base_name: &str, sub_prefix: &str) -> String {
    if sub_prefix.is_empty() {
        base_name.to_string()
    } else {
        format!("{base_name}({sub_prefix})")
    }
}

/// Executes `program` cleanly with `GATE_STEP_TIMEOUT_MS` and builds a `Layer::BuildD1` `StepResult`.
#[must_use]
pub fn run_bounded_step(
    name: &str,
    program: &str,
    args: &[&str],
    root: &Path,
    ok_summary: &str,
    fail_summary: &str,
) -> StepResult {
    run_bounded_step_env_timed(
        name,
        program,
        args,
        &[],
        root,
        GATE_STEP_TIMEOUT_MS,
        ok_summary,
        fail_summary,
    )
}

/// Executes `program` cleanly with an explicit `timeout_ms` and builds a `Layer::BuildD1` `StepResult`.
#[must_use]
pub fn run_bounded_step_timed(
    name: &str,
    program: &str,
    args: &[&str],
    root: &Path,
    timeout_ms: u64,
    ok_summary: &str,
    fail_summary: &str,
) -> StepResult {
    run_bounded_step_env_timed(
        name,
        program,
        args,
        &[],
        root,
        timeout_ms,
        ok_summary,
        fail_summary,
    )
}

/// Executes `program` with custom `envs` and builds a `Layer::BuildD1` `StepResult`.
#[must_use]
pub fn run_bounded_step_env(
    name: &str,
    program: &str,
    args: &[&str],
    envs: &[(&str, &str)],
    root: &Path,
    ok_summary: &str,
    fail_summary: &str,
) -> StepResult {
    run_bounded_step_env_timed(
        name,
        program,
        args,
        envs,
        root,
        GATE_STEP_TIMEOUT_MS,
        ok_summary,
        fail_summary,
    )
}

/// Executes `program` with custom `envs` and an explicit `timeout_ms`, building a `Layer::BuildD1` `StepResult`.
#[must_use]
#[expect(
    clippy::too_many_arguments,
    reason = "Explicit step metadata, environment overrides, and timeout avoid bundling transient call arguments"
)]
pub fn run_bounded_step_env_timed(
    name: &str,
    program: &str,
    args: &[&str],
    envs: &[(&str, &str)],
    root: &Path,
    timeout_ms: u64,
    ok_summary: &str,
    fail_summary: &str,
) -> StepResult {
    let outcome = run_command_bounded_env(program, args, envs, root, timeout_ms);
    step_from_command_output(name, program, timeout_ms, outcome, ok_summary, fail_summary)
}

/// Converts bounded command execution output into a uniform `Layer::BuildD1` `StepResult`.
#[must_use]
pub fn step_from_command_output(
    name: &str,
    program: &str,
    timeout_ms: u64,
    outcome: Result<CommandOutput, String>,
    ok_summary: &str,
    fail_summary: &str,
) -> StepResult {
    match outcome {
        Ok(out) if out.timed_out => StepResult {
            name: name.to_string(),
            layer: Layer::BuildD1,
            status: Status::Fail,
            duration_ms: out.duration_ms,
            summary: format!("Step timed out after {timeout_ms} ms while running `{program}`."),
            details: Vec::new(),
            test_counts: None,
        },
        Ok(out) if out.exit_code == Some(0) => StepResult {
            name: name.to_string(),
            layer: Layer::BuildD1,
            status: Status::Pass,
            duration_ms: out.duration_ms,
            summary: ok_summary.to_string(),
            details: Vec::new(),
            test_counts: None,
        },
        Ok(out) => StepResult {
            name: name.to_string(),
            layer: Layer::BuildD1,
            status: Status::Fail,
            duration_ms: out.duration_ms,
            summary: fail_summary.to_string(),
            details: collect_failure_tail(&out.stdout, &out.stderr),
            test_counts: None,
        },
        Err(err) => StepResult {
            name: name.to_string(),
            layer: Layer::BuildD1,
            status: Status::Fail,
            duration_ms: 0,
            summary: err,
            details: Vec::new(),
            test_counts: None,
        },
    }
}

/// Extracts up to the last 25 non-empty lines from stderr followed by stdout.
#[must_use]
pub fn collect_failure_tail(stdout: &str, stderr: &str) -> Vec<String> {
    let mut lines: Vec<String> = stderr
        .lines()
        .chain(stdout.lines())
        .map(str::trim_end)
        .filter(|l| !l.trim().is_empty())
        .map(ToString::to_string)
        .collect();
    if lines.len() > 25 {
        lines.drain(0..lines.len() - 25);
    }
    lines
}

/// Returns `true` when `.github/workflows` contains at least one `.yml` or `.yaml` workflow file.
#[must_use]
pub fn repo_has_gha_workflows(root: &Path) -> bool {
    let wf_dir = root.join(".github/workflows");
    let Ok(entries) = std::fs::read_dir(&wf_dir) else {
        return false;
    };
    entries.flatten().any(|entry| {
        entry
            .file_name()
            .to_str()
            .is_some_and(|n| n.ends_with(".yml") || n.ends_with(".yaml"))
    })
}

/// Returns `true` when `snapshot` contains at least one `.github/workflows/*.yml|yaml` file.
#[must_use]
pub fn snapshot_has_gha_workflows(snapshot: &WorkspaceSnapshot) -> bool {
    snapshot.files().iter().any(|file| {
        file.rel_path.starts_with(".github/workflows/")
            && (file.rel_path.ends_with(".yml") || file.rel_path.ends_with(".yaml"))
    })
}

/// Runs `zizmor --offline .github/workflows` when installed, or emits a `Degraded` step with install hint.
#[must_use]
pub fn run_gha_zizmor_step(root: &Path) -> StepResult {
    run_gha_zizmor_step_timed(root, GATE_STEP_TIMEOUT_MS)
}

/// Runs `zizmor --offline .github/workflows` with an explicit `timeout_ms`.
#[must_use]
pub fn run_gha_zizmor_step_timed(root: &Path, timeout_ms: u64) -> StepResult {
    if probe_tool("zizmor", "--version", root).is_none() {
        return StepResult {
            name: "gha_zizmor".to_string(),
            layer: Layer::BuildD1,
            status: Status::Degraded,
            duration_ms: 0,
            summary: "GitHub Actions workflows found, but `zizmor` is missing.".to_string(),
            details: vec![
                "Install: brew install zizmor or cargo install zizmor --locked".to_string(),
            ],
            test_counts: None,
        };
    }
    run_bounded_step_timed(
        "gha_zizmor",
        "zizmor",
        &["--offline", ".github/workflows"],
        root,
        timeout_ms,
        "`zizmor --offline .github/workflows` passed cleanly",
        "zizmor detected GitHub Actions workflow security findings.",
    )
}

/// Evaluates `.deslop/baseline.json` regressions against `findings` when a baseline file exists.
///
/// # Errors
/// Returns an error if reading or parsing `.deslop/baseline.json` fails.
pub fn evaluate_optional_baseline(
    root: &Path,
    findings: &[core_contract::types::Finding],
    existing_files: &BTreeSet<String>,
) -> Result<Vec<String>, String> {
    let baseline_path = root.join(".deslop/baseline.json");
    if !baseline_path.is_file() {
        return Ok(Vec::new());
    }
    let raw = fs::read_to_string(&baseline_path).map_err(|err| {
        format!(
            "Failed reading ratchet baseline '{}': {err}.",
            baseline_path.display()
        )
    })?;
    let baseline = parse_baseline_json(&raw)?;
    let mut current: BTreeMap<String, BTreeMap<String, usize>> = BTreeMap::new();
    for f in findings {
        *current
            .entry(f.rule_id.clone())
            .or_default()
            .entry(f.file.clone())
            .or_insert(0) += 1;
    }
    let report = evaluate_ratchet(&baseline, &current, existing_files, &BTreeSet::new());
    Ok(report.regressions)
}
