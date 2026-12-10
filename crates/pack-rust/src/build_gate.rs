//! Post-build D1 Rust verification steps (`fmt`, `clippy`, `test`, `deny`, `machete`, `deslop-please`).

use std::path::Path;

use core_contract::fs_util::{probe_tool, run_command_bounded};
use core_contract::types::{Layer, Status, StepResult};
use core_runner::pack::{FailFastMode, GateContext, missing_tool_step};

const STEP_TIMEOUT_MS: u64 = 180_000;

/// Runs Rust D1 build verification checks honoring `--skip` and `--fail-fast`.
#[must_use]
pub fn run_rust_build_steps(ctx: &GateContext<'_>) -> Vec<StepResult> {
    let mut steps = Vec::new();

    type GateStepFn = fn(&GateContext<'_>) -> StepResult;
    let planned: &[(&str, GateStepFn)] = &[
        ("rust_fmt", run_fmt_step),
        ("rust_clippy", run_clippy_step),
        ("rust_test", run_test_step),
        ("rust_deny", run_deny_step),
        ("rust_machete", run_machete_step),
        ("rust_deslop_please", run_deslop_please_step),
    ];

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

fn run_fmt_step(ctx: &GateContext<'_>) -> StepResult {
    run_cmd_step(
        "rust_fmt",
        "cargo",
        &["fmt", "--all", "--", "--check"],
        ctx.root,
        "All Rust files are properly formatted",
        "Formatting issues detected — run `cargo fmt --all` to fix them.",
    )
}

fn run_clippy_step(ctx: &GateContext<'_>) -> StepResult {
    run_cmd_step(
        "rust_clippy",
        "cargo",
        &[
            "clippy",
            "--workspace",
            "--all-targets",
            "--",
            "-D",
            "warnings",
        ],
        ctx.root,
        "Clippy passed with zero warnings",
        "Clippy reported warnings or errors — fix them before proceeding.",
    )
}

fn run_test_step(ctx: &GateContext<'_>) -> StepResult {
    if probe_tool("cargo-nextest", "--version", ctx.root).is_some() {
        let nextest = run_cmd_step(
            "rust_test",
            "cargo",
            &["nextest", "run", "--workspace", "--no-tests=warn"],
            ctx.root,
            "Workspace tests passed via cargo-nextest",
            "Tests failed via cargo-nextest.",
        );
        if nextest.status != Status::Pass {
            return nextest;
        }
        let doc = run_cmd_step(
            "rust_test",
            "cargo",
            &["test", "--workspace", "--doc"],
            ctx.root,
            "Workspace unit, integration, and doc tests passed cleanly",
            "Doctests failed.",
        );
        return doc;
    }

    run_cmd_step(
        "rust_test",
        "cargo",
        &["test", "--workspace"],
        ctx.root,
        "All workspace unit, integration, and doc tests passed",
        "Cargo tests failed.",
    )
}

fn run_deny_step(ctx: &GateContext<'_>) -> StepResult {
    if !ctx.root.join("deny.toml").is_file() {
        return StepResult {
            name: "rust_deny".to_string(),
            layer: Layer::BuildD1,
            status: Status::Degraded,
            duration_ms: 0,
            summary: "No `deny.toml` found; license and advisory checks were skipped. Run `deslop init --apply` to create one.".to_string(),
            details: Vec::new(),
        };
    }
    if probe_tool("cargo-deny", "--version", ctx.root).is_none() {
        return missing_tool_step("rust_deny", "cargo install cargo-deny --locked");
    }
    run_cmd_step(
        "rust_deny",
        "cargo",
        &["deny", "check"],
        ctx.root,
        "cargo-deny passed licenses, advisories, bans, and sources",
        "cargo-deny reported license, ban, or security issues.",
    )
}

fn run_machete_step(ctx: &GateContext<'_>) -> StepResult {
    if probe_tool("cargo-machete", "--version", ctx.root).is_none() {
        return missing_tool_step("rust_machete", "cargo install cargo-machete --locked");
    }
    run_cmd_step(
        "rust_machete",
        "cargo-machete",
        &["."],
        ctx.root,
        "No unused Cargo dependencies found",
        "Unused dependencies found in Cargo.toml — remove them to speed up builds.",
    )
}

fn run_deslop_please_step(ctx: &GateContext<'_>) -> StepResult {
    let available = run_command_bounded("deslop-please", &["--help"], ctx.root, 3_000)
        .is_ok_and(|out| out.exit_code == Some(0));
    if !available {
        return missing_tool_step("rust_deslop_please", "cargo install deslop-please --locked");
    }
    run_cmd_step(
        "rust_deslop_please",
        "deslop-please",
        &[],
        ctx.root,
        "No module cycles, tangles, field leaks, shallow modules, wide dirs, or long files",
        "Structural architecture lints failed in deslop-please.",
    )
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
        Ok(out) => {
            if out.timed_out {
                StepResult {
                    name: name.to_string(),
                    layer: Layer::BuildD1,
                    status: Status::Fail,
                    duration_ms: out.duration_ms,
                    summary: format!(
                        "Step timed out after {STEP_TIMEOUT_MS} ms while running `{program}`."
                    ),
                    details: Vec::new(),
                }
            } else if out.exit_code == Some(0) {
                StepResult {
                    name: name.to_string(),
                    layer: Layer::BuildD1,
                    status: Status::Pass,
                    duration_ms: out.duration_ms,
                    summary: ok_summary.to_string(),
                    details: Vec::new(),
                }
            } else {
                let tail = collect_failure_tail(&out.stdout, &out.stderr);
                StepResult {
                    name: name.to_string(),
                    layer: Layer::BuildD1,
                    status: Status::Fail,
                    duration_ms: out.duration_ms,
                    summary: fail_summary.to_string(),
                    details: tail,
                }
            }
        }
        Err(err) => StepResult {
            name: name.to_string(),
            layer: Layer::BuildD1,
            status: Status::Fail,
            duration_ms: 0,
            summary: err,
            details: Vec::new(),
        },
    }
}

fn collect_failure_tail(stdout: &str, stderr: &str) -> Vec<String> {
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
