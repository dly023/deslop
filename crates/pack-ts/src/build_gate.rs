//! Post-build D1 TypeScript checks (`tsc --noEmit`, `oxlint`/`biome`/`eslint`, `knip`) and target-triggered `pre-pr` D2 `ts_tla` across root and nested monorepo projects.

use std::path::{Path, PathBuf};

use core_contract::types::{Phase, Status, StepResult};
use core_runner::pack::{FailFastMode, GateContext, missing_tool_step, resolve_gate_snapshot};
use core_runner::step_exec::{qualify_step_name, run_bounded_step_timed, should_skip_step};

use crate::node_bin::resolve_node_bin;

/// Runs TypeScript D1 verification steps across discovered TS roots honoring `--skip`, `--fail-fast`, and `gate_timeout_ms`.
#[must_use]
pub fn run_ts_build_steps(ctx: &GateContext<'_>) -> Vec<StepResult> {
    let snapshot = resolve_gate_snapshot(ctx);
    let ts_roots = snapshot.roots().ts_roots();
    let timeout_ms = ctx.config.gate_timeout_ms;
    let targets: Vec<(String, PathBuf)> = if ts_roots.is_empty() {
        vec![(String::new(), ctx.root.to_path_buf())]
    } else {
        ts_roots
            .iter()
            .map(|sub| {
                let path = if sub.is_empty() {
                    ctx.root.to_path_buf()
                } else {
                    ctx.root.join(sub)
                };
                (sub.clone(), path)
            })
            .collect()
    };

    type TsStepFn = fn(&Path, &Path, u64) -> StepResult;
    let planned: &[(&str, TsStepFn)] = &[
        ("ts_typecheck", run_typecheck_step),
        ("ts_lint", run_lint_step),
        ("ts_knip", run_knip_step),
    ];

    let mut steps = Vec::new();
    for (sub, target_root) in &targets {
        for (name, func) in planned {
            let qualified = qualify_step_name(name, sub);
            if should_skip_step(ctx.skip_steps, name, &qualified) {
                continue;
            }
            let mut res = func(ctx.root, target_root, timeout_ms);
            res.name = qualified;
            let failed = res.status == Status::Fail;
            steps.push(res);
            if failed && ctx.fail_fast == FailFastMode::StopOnFailure {
                return steps;
            }
        }

        let tla_name = qualify_step_name("ts_tla", sub);
        if ctx.phase == Phase::PrePr && !should_skip_step(ctx.skip_steps, "ts_tla", &tla_name) {
            let layout = if targets.len() == 1 {
                crate::tla::TargetLayout::SingleTarget
            } else {
                crate::tla::TargetLayout::MultiTarget
            };
            let specs = crate::tla::discover_tla_specs_in_snapshot(
                ctx.root,
                target_root,
                sub,
                ctx.config,
                layout,
                snapshot.files(),
            );
            if !specs.is_empty() {
                let mut res =
                    crate::tla::run_tla_step_timed(ctx.root, target_root, &specs, timeout_ms);
                res.name = tla_name;
                let failed = res.status == Status::Fail;
                steps.push(res);
                if failed && ctx.fail_fast == FailFastMode::StopOnFailure {
                    return steps;
                }
            }
        }
    }

    if ctx.phase == Phase::PrePr && !should_skip_step(ctx.skip_steps, "ts_tla", "ts_tla") {
        let partition = crate::tla::partition_configured_tla_specs(
            ctx.root,
            &targets,
            &ctx.config.ts_tla_specs,
        );
        if !partition.missing_or_invalid.is_empty() {
            let res = crate::tla::missing_specs_step(&partition.missing_or_invalid);
            steps.push(res);
            if ctx.fail_fast == FailFastMode::StopOnFailure {
                return steps;
            }
        }
        if !partition.unowned_root_specs.is_empty() {
            let res = crate::tla::run_tla_step_timed(
                ctx.root,
                ctx.root,
                &partition.unowned_root_specs,
                timeout_ms,
            );
            steps.push(res);
        }
    }
    steps
}

fn run_typecheck_step(workspace_root: &Path, target_root: &Path, timeout_ms: u64) -> StepResult {
    if let Some((bin, _ver)) = resolve_node_bin(workspace_root, target_root, "tsc", "--version") {
        return run_bounded_step_timed(
            "ts_typecheck",
            &bin,
            &["--noEmit"],
            target_root,
            timeout_ms,
            "`tsc --noEmit` passed cleanly",
            "`tsc --noEmit` reported TypeScript type errors.",
        );
    }
    missing_tool_step(
        "ts_typecheck",
        "bun add -d typescript or npm i -g typescript",
    )
}

fn run_lint_step(workspace_root: &Path, target_root: &Path, timeout_ms: u64) -> StepResult {
    if let Some((bin, _ver)) = resolve_node_bin(workspace_root, target_root, "oxlint", "--version")
    {
        return run_bounded_step_timed(
            "ts_lint",
            &bin,
            &["."],
            target_root,
            timeout_ms,
            "`oxlint` passed cleanly",
            "`oxlint` reported TypeScript lint errors.",
        );
    }
    if let Some((bin, _ver)) = resolve_node_bin(workspace_root, target_root, "biome", "--version") {
        return run_bounded_step_timed(
            "ts_lint",
            &bin,
            &["check", "."],
            target_root,
            timeout_ms,
            "`biome check` passed cleanly",
            "`biome check` reported lint or formatting issues.",
        );
    }
    if let Some((bin, _ver)) = resolve_node_bin(workspace_root, target_root, "eslint", "--version")
    {
        return run_bounded_step_timed(
            "ts_lint",
            &bin,
            &["."],
            target_root,
            timeout_ms,
            "`eslint` passed cleanly",
            "`eslint` reported lint violations.",
        );
    }
    missing_tool_step("ts_lint", "bun add -d oxlint (or biome / eslint)")
}

fn run_knip_step(workspace_root: &Path, target_root: &Path, timeout_ms: u64) -> StepResult {
    if let Some((bin, _ver)) = resolve_node_bin(workspace_root, target_root, "knip", "--version") {
        return run_bounded_step_timed(
            "ts_knip",
            &bin,
            &[],
            target_root,
            timeout_ms,
            "`knip` found zero unused TypeScript files or exports",
            "`knip` found dead files, exports, or unused dependencies.",
        );
    }
    missing_tool_step("ts_knip", "bun add -d knip")
}
