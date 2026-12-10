//! Post-build D1 TypeScript checks (`tsc --noEmit`, `oxlint`/`biome`/`eslint`, `knip`).

use std::path::Path;

use core_contract::fs_util::{probe_tool, run_command_bounded};
use core_contract::types::{Layer, Status, StepResult};
use core_runner::pack::{FailFastMode, GateContext, missing_tool_step};

const STEP_TIMEOUT_MS: u64 = 180_000;

/// Runs TypeScript D1 verification steps honoring `--skip` and `--fail-fast`.
#[must_use]
pub fn run_ts_build_steps(ctx: &GateContext<'_>) -> Vec<StepResult> {
    type TsStepFn = fn(&GateContext<'_>) -> StepResult;
    let planned: &[(&str, TsStepFn)] = &[
        ("ts_typecheck", run_typecheck_step),
        ("ts_lint", run_lint_step),
        ("ts_knip", run_knip_step),
    ];

    let mut steps = Vec::new();
    for (name, func) in planned {
        if ctx.skip_steps.iter().any(|s| s == name) {
            continue;
        }
        let res = func(ctx);
        let failed = res.status == Status::Fail;
        steps.push(res);
        if failed && ctx.fail_fast == FailFastMode::StopOnFailure {
            break;
        }
    }
    steps
}

fn run_typecheck_step(ctx: &GateContext<'_>) -> StepResult {
    if probe_tool("tsc", "--version", ctx.root).is_some() {
        return run_cmd_step(
            "ts_typecheck",
            "tsc",
            &["--noEmit"],
            ctx.root,
            "`tsc --noEmit` passed cleanly",
            "`tsc --noEmit` reported TypeScript type errors.",
        );
    }
    let local_tsc = ctx.root.join("node_modules/.bin/tsc");
    if local_tsc.is_file() {
        return run_cmd_step(
            "ts_typecheck",
            &local_tsc.to_string_lossy(),
            &["--noEmit"],
            ctx.root,
            "`tsc --noEmit` passed cleanly",
            "`tsc --noEmit` reported TypeScript type errors.",
        );
    }
    missing_tool_step(
        "ts_typecheck",
        "bun add -d typescript or npm i -g typescript",
    )
}

fn run_lint_step(ctx: &GateContext<'_>) -> StepResult {
    if probe_tool("oxlint", "--version", ctx.root).is_some() {
        return run_cmd_step(
            "ts_lint",
            "oxlint",
            &["."],
            ctx.root,
            "`oxlint` passed cleanly",
            "`oxlint` reported TypeScript lint errors.",
        );
    }
    if probe_tool("biome", "--version", ctx.root).is_some() {
        return run_cmd_step(
            "ts_lint",
            "biome",
            &["check", "."],
            ctx.root,
            "`biome check` passed cleanly",
            "`biome check` reported lint or formatting issues.",
        );
    }
    if probe_tool("eslint", "--version", ctx.root).is_some() {
        return run_cmd_step(
            "ts_lint",
            "eslint",
            &["."],
            ctx.root,
            "`eslint` passed cleanly",
            "`eslint` reported lint violations.",
        );
    }
    missing_tool_step("ts_lint", "bun add -d oxlint (or biome / eslint)")
}

fn run_knip_step(ctx: &GateContext<'_>) -> StepResult {
    if probe_tool("knip", "--version", ctx.root).is_some() {
        return run_cmd_step(
            "ts_knip",
            "knip",
            &[],
            ctx.root,
            "`knip` found zero unused TypeScript files or exports",
            "`knip` found dead files, exports, or unused dependencies.",
        );
    }
    missing_tool_step("ts_knip", "bun add -d knip")
}

fn run_cmd_step(
    name: &str,
    program: &str,
    args: &[&str],
    root: &Path,
    ok_summary: &str,
    fail_summary: &str,
) -> StepResult {
    match run_command_bounded(program, args, root, STEP_TIMEOUT_MS) {
        Ok(out) if out.timed_out => StepResult {
            name: name.to_string(),
            layer: Layer::BuildD1,
            status: Status::Fail,
            duration_ms: out.duration_ms,
            summary: format!("Step timed out after {STEP_TIMEOUT_MS} ms running `{program}`."),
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
        Ok(out) => {
            let mut lines: Vec<String> = out
                .stderr
                .lines()
                .chain(out.stdout.lines())
                .filter(|l| !l.trim().is_empty())
                .map(ToString::to_string)
                .collect();
            if lines.len() > 20 {
                lines.drain(0..lines.len() - 20);
            }
            StepResult {
                name: name.to_string(),
                layer: Layer::BuildD1,
                status: Status::Fail,
                duration_ms: out.duration_ms,
                summary: fail_summary.to_string(),
                details: lines,
                test_counts: None,
            }
        }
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
