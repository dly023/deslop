//! Post-build D1 Go verification steps (`gofmt`, `go vet`, `go test -race`, `golangci-lint`, `go-arch-lint`, `govulncheck`).

use std::path::Path;

use core_contract::fs_util::{probe_tool, run_command_bounded};
use core_contract::types::{Layer, Status, StepResult};
use core_runner::pack::{FailFastMode, GateContext, missing_tool_step};

const STEP_TIMEOUT_MS: u64 = 180_000;

/// Runs Go D1 checks honoring `--skip` and `--fail-fast`.
#[must_use]
pub fn run_go_build_steps(ctx: &GateContext<'_>) -> Vec<StepResult> {
    type GoStepFn = fn(&GateContext<'_>) -> StepResult;
    let planned: &[(&str, GoStepFn)] = &[
        ("go_fmt", run_gofmt_step),
        ("go_vet", run_govet_step),
        ("go_test_race", run_gotest_race_step),
        ("go_golangci_lint", run_golangci_step),
        ("go_arch_lint", run_goarchlint_step),
        ("go_govulncheck", run_govulncheck_step),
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

fn run_gofmt_step(ctx: &GateContext<'_>) -> StepResult {
    if probe_tool("gofmt", "-h", ctx.root).is_none()
        && probe_tool("go", "version", ctx.root).is_none()
    {
        return missing_tool_step("go_fmt", "https://go.dev/dl/");
    }
    match run_command_bounded("gofmt", &["-l", "."], ctx.root, STEP_TIMEOUT_MS) {
        Ok(out) if out.exit_code == Some(0) && out.stdout.trim().is_empty() => StepResult {
            name: "go_fmt".to_string(),
            layer: Layer::BuildD1,
            status: Status::Pass,
            duration_ms: out.duration_ms,
            summary: "All Go files are properly formatted (`gofmt -l .`)".to_string(),
            details: Vec::new(),
            test_counts: None,
        },
        Ok(out) => StepResult {
            name: "go_fmt".to_string(),
            layer: Layer::BuildD1,
            status: Status::Fail,
            duration_ms: out.duration_ms,
            summary: "Unformatted Go files detected — run `gofmt -w .` to fix them.".to_string(),
            details: out
                .stdout
                .lines()
                .take(20)
                .map(ToString::to_string)
                .collect(),
            test_counts: None,
        },
        Err(err) => StepResult {
            name: "go_fmt".to_string(),
            layer: Layer::BuildD1,
            status: Status::Degraded,
            duration_ms: 0,
            summary: err,
            details: Vec::new(),
            test_counts: None,
        },
    }
}

fn run_govet_step(ctx: &GateContext<'_>) -> StepResult {
    if probe_tool("go", "version", ctx.root).is_none() {
        return missing_tool_step("go_vet", "https://go.dev/dl/");
    }
    run_cmd_step(
        "go_vet",
        "go",
        &["vet", "./..."],
        ctx.root,
        "`go vet ./...` passed cleanly",
        "`go vet ./...` found suspicious Go constructs.",
    )
}

fn run_gotest_race_step(ctx: &GateContext<'_>) -> StepResult {
    if probe_tool("go", "version", ctx.root).is_none() {
        return missing_tool_step("go_test_race", "https://go.dev/dl/");
    }
    run_cmd_step(
        "go_test_race",
        "go",
        &["test", "-race", "./..."],
        ctx.root,
        "`go test -race ./...` passed with zero data races",
        "`go test -race ./...` failed or detected a race condition.",
    )
}

fn run_golangci_step(ctx: &GateContext<'_>) -> StepResult {
    if probe_tool("golangci-lint", "--version", ctx.root).is_none() {
        return missing_tool_step(
            "go_golangci_lint",
            "brew install golangci-lint or go install github.com/golangci/golangci-lint/v2/cmd/golangci-lint@latest",
        );
    }
    run_cmd_step(
        "go_golangci_lint",
        "golangci-lint",
        &["run"],
        ctx.root,
        "`golangci-lint run` passed cleanly",
        "`golangci-lint run` reported lint violations.",
    )
}

fn run_goarchlint_step(ctx: &GateContext<'_>) -> StepResult {
    if !ctx.root.join(".go-arch-lint.yml").is_file() {
        return missing_tool_step(
            "go_arch_lint",
            "deslop init --apply (creates .go-arch-lint.yml)",
        );
    }
    if probe_tool("go-arch-lint", "version", ctx.root).is_none() {
        return missing_tool_step(
            "go_arch_lint",
            "go install github.com/fe3dback/go-arch-lint/v3@latest",
        );
    }
    run_cmd_step(
        "go_arch_lint",
        "go-arch-lint",
        &["check"],
        ctx.root,
        "`go-arch-lint check` passed deep architecture verification",
        "`go-arch-lint check` reported component boundary or DI gate violations.",
    )
}

fn run_govulncheck_step(ctx: &GateContext<'_>) -> StepResult {
    if probe_tool("govulncheck", "-version", ctx.root).is_none() {
        return missing_tool_step(
            "go_govulncheck",
            "go install golang.org/x/vuln/cmd/govulncheck@latest",
        );
    }
    run_cmd_step(
        "go_govulncheck",
        "govulncheck",
        &["./..."],
        ctx.root,
        "`govulncheck ./...` found no reachable Go vulnerabilities",
        "`govulncheck ./...` detected reachable vulnerable dependencies.",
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
