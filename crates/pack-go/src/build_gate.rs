//! Post-build D1 Go verification steps (`gofmt`, `go vet`, `mygo vet`, `go test -race`, `golangci-lint`, `deadcode`, `go-arch-lint`, `govulncheck`).

use std::fs;
use std::path::{Path, PathBuf};

use core_contract::types::{Lang, Layer, Phase, Status, StepResult};
use core_io::{probe_tool, run_command_bounded};
use core_runner::pack::{FailFastMode, GateContext, missing_tool_step, resolve_gate_snapshot};
use core_runner::step_exec::{qualify_step_name, run_bounded_step_timed, should_skip_step};
use core_scanner::walker::{ScannedFile, read_file_text};
use core_scanner::workspace_roots::WorkspaceRoots;

/// Discovers Go module roots (`go.mod`) at `root` and nested subdirectories up to 3 levels deep.
#[must_use]
pub fn discover_go_module_roots(root: &Path) -> Vec<PathBuf> {
    WorkspaceRoots::discover_on_disk(root)
        .go_roots()
        .iter()
        .map(|sub| {
            if sub.is_empty() {
                root.to_path_buf()
            } else {
                root.join(sub)
            }
        })
        .collect()
}

/// Runs Go D1 checks across root and discovered monorepo Go modules honoring `--skip` and `--fail-fast`.
#[must_use]
pub fn run_go_build_steps(ctx: &GateContext<'_>) -> Vec<StepResult> {
    let snapshot = resolve_gate_snapshot(ctx);
    let go_roots = snapshot.roots().go_roots();
    let timeout_ms = ctx.config.gate_timeout_ms;
    let targets: Vec<(String, PathBuf)> = if go_roots.is_empty() {
        vec![(String::new(), ctx.root.to_path_buf())]
    } else {
        go_roots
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

    type GoStepFn = fn(&Path, u64) -> StepResult;
    let planned: &[(&str, GoStepFn)] = &[
        ("go_fmt", run_gofmt_step),
        ("go_vet", run_govet_step),
        ("go_mygo_vet", run_mygovet_step),
        ("go_mobile_tags", run_gomobile_tags_step),
        ("go_test_race", run_gotest_race_step),
        ("go_golangci_lint", run_golangci_step),
        ("go_deadcode", run_deadcode_step),
        ("go_arch_lint", run_goarchlint_step),
        ("go_govulncheck", run_govulncheck_step),
    ];

    let mut steps = Vec::new();
    for (sub, mod_root) in &targets {
        let has_mygo = mod_root.join("go.mod").is_file()
            && fs::read_to_string(mod_root.join("go.mod"))
                .is_ok_and(|raw| raw.contains("github.com/egoist/mygo/cmd/mygo"));
        let has_mobile_tags = snapshot_mod_has_mobile_build_tags(snapshot.files(), sub);
        for (name, func) in planned {
            if *name == "go_mygo_vet" && !has_mygo {
                continue;
            }
            if *name == "go_mobile_tags" && !has_mobile_tags {
                continue;
            }
            let qualified = qualify_step_name(name, sub);
            if should_skip_step(ctx.skip_steps, name, &qualified) {
                continue;
            }
            let mut res = func(mod_root, timeout_ms);
            res.name = qualified;
            let failed = res.status == Status::Fail;
            steps.push(res);
            if failed && ctx.fail_fast == FailFastMode::StopOnFailure {
                return steps;
            }
        }

        if ctx.phase == Phase::PrePr {
            for (name, func) in [
                ("go_nilaway", run_nilaway_step as GoStepFn),
                ("go_capslock", run_capslock_step as GoStepFn),
            ] {
                let qualified = qualify_step_name(name, sub);
                if should_skip_step(ctx.skip_steps, name, &qualified) {
                    continue;
                }
                let mut res = func(mod_root, timeout_ms);
                res.name = qualified;
                let failed = res.status == Status::Fail;
                steps.push(res);
                if failed && ctx.fail_fast == FailFastMode::StopOnFailure {
                    return steps;
                }
            }
        }
    }
    steps
}

fn run_gofmt_step(root: &Path, timeout_ms: u64) -> StepResult {
    if probe_tool("gofmt", "-h", root).is_none() && probe_tool("go", "version", root).is_none() {
        return missing_tool_step("go_fmt", "https://go.dev/dl/");
    }
    match run_command_bounded("gofmt", &["-l", "."], root, timeout_ms) {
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

fn run_govet_step(root: &Path, timeout_ms: u64) -> StepResult {
    if probe_tool("go", "version", root).is_none() {
        return missing_tool_step("go_vet", "https://go.dev/dl/");
    }
    run_bounded_step_timed(
        "go_vet",
        "go",
        &["vet", "./..."],
        root,
        timeout_ms,
        "`go vet ./...` passed cleanly",
        "`go vet ./...` found suspicious Go constructs.",
    )
}

fn run_mygovet_step(root: &Path, timeout_ms: u64) -> StepResult {
    if probe_tool("go", "version", root).is_none() {
        return missing_tool_step("go_mygo_vet", "https://go.dev/dl/");
    }
    run_bounded_step_timed(
        "go_mygo_vet",
        "go",
        &["tool", "mygo", "vet", "."],
        root,
        timeout_ms,
        "`go tool mygo vet .` passed cleanly",
        "`go tool mygo vet .` detected MyGo UI anti-patterns.",
    )
}

fn run_deadcode_step(root: &Path, timeout_ms: u64) -> StepResult {
    if probe_tool("deadcode", "-h", root).is_none() {
        return missing_tool_step(
            "go_deadcode",
            "go install golang.org/x/tools/cmd/deadcode@latest",
        );
    }
    match run_command_bounded("deadcode", &["-test", "./..."], root, timeout_ms) {
        Ok(out) if out.exit_code == Some(0) && out.stdout.trim().is_empty() => StepResult {
            name: "go_deadcode".to_string(),
            layer: Layer::BuildD1,
            status: Status::Pass,
            duration_ms: out.duration_ms,
            summary: "`deadcode -test ./...` found zero unreachable Go functions".to_string(),
            details: Vec::new(),
            test_counts: None,
        },
        Ok(out) => StepResult {
            name: "go_deadcode".to_string(),
            layer: Layer::BuildD1,
            status: Status::Fail,
            duration_ms: out.duration_ms,
            summary: "`deadcode -test ./...` detected unreachable Go functions — delete dead code or wire it cleanly.".to_string(),
            details: out
                .stdout
                .lines()
                .chain(out.stderr.lines())
                .filter(|l| !l.trim().is_empty())
                .take(20)
                .map(ToString::to_string)
                .collect(),
            test_counts: None,
        },
        Err(err) => StepResult {
            name: "go_deadcode".to_string(),
            layer: Layer::BuildD1,
            status: Status::Degraded,
            duration_ms: 0,
            summary: err,
            details: Vec::new(),
            test_counts: None,
        },
    }
}

fn run_gotest_race_step(root: &Path, timeout_ms: u64) -> StepResult {
    if probe_tool("go", "version", root).is_none() {
        return missing_tool_step("go_test_race", "https://go.dev/dl/");
    }
    run_bounded_step_timed(
        "go_test_race",
        "go",
        &["test", "-race", "-shuffle=on", "-count=1", "./..."],
        root,
        timeout_ms,
        "`go test -race -shuffle=on -count=1 ./...` passed with zero data races",
        "`go test -race -shuffle=on -count=1 ./...` failed or detected a race condition.",
    )
}

fn run_gomobile_tags_step(root: &Path, timeout_ms: u64) -> StepResult {
    if probe_tool("go", "version", root).is_none() {
        return missing_tool_step("go_mobile_tags", "https://go.dev/dl/");
    }
    run_bounded_step_timed(
        "go_mobile_tags",
        "go",
        &["test", "-tags", "ios", "-run", "^$", "./..."],
        root,
        timeout_ms,
        "`go test -tags ios -run ^$ ./...` compiled all mobile-tagged Go packages cleanly",
        "`go test -tags ios -run ^$ ./...` failed — check `//go:build ios || android` stub parity.",
    )
}

fn snapshot_mod_has_mobile_build_tags(files: &[ScannedFile], sub_prefix: &str) -> bool {
    let clean = sub_prefix.trim().trim_matches('/');
    let prefix = if clean.is_empty() {
        String::new()
    } else {
        format!("{clean}/")
    };
    files.iter().any(|file| {
        if file.lang != Lang::Go || file.is_manifest {
            return false;
        }
        if !prefix.is_empty() && !file.rel_path.starts_with(&prefix) {
            return false;
        }
        read_file_text(file).is_some_and(|raw| {
            raw.lines().take(20).any(|l| {
                l.starts_with("//go:build") && (l.contains("ios") || l.contains("android"))
            })
        })
    })
}

fn run_golangci_step(root: &Path, timeout_ms: u64) -> StepResult {
    if probe_tool("golangci-lint", "--version", root).is_none() {
        return missing_tool_step(
            "go_golangci_lint",
            "brew install golangci-lint or go install github.com/golangci/golangci-lint/v2/cmd/golangci-lint@latest",
        );
    }
    run_bounded_step_timed(
        "go_golangci_lint",
        "golangci-lint",
        &["run"],
        root,
        timeout_ms,
        "`golangci-lint run` passed cleanly",
        "`golangci-lint run` reported lint violations.",
    )
}

fn run_goarchlint_step(root: &Path, timeout_ms: u64) -> StepResult {
    if !root.join(".go-arch-lint.yml").is_file() {
        return missing_tool_step(
            "go_arch_lint",
            "deslop init --apply (creates .go-arch-lint.yml)",
        );
    }
    if probe_tool("go-arch-lint", "version", root).is_none() {
        return missing_tool_step(
            "go_arch_lint",
            "go install github.com/fe3dback/go-arch-lint/v3@latest",
        );
    }
    run_bounded_step_timed(
        "go_arch_lint",
        "go-arch-lint",
        &["check"],
        root,
        timeout_ms,
        "`go-arch-lint check` passed deep architecture verification",
        "`go-arch-lint check` reported component boundary or DI gate violations.",
    )
}

fn run_govulncheck_step(root: &Path, timeout_ms: u64) -> StepResult {
    if probe_tool("govulncheck", "-version", root).is_none() {
        return missing_tool_step(
            "go_govulncheck",
            "go install golang.org/x/vuln/cmd/govulncheck@latest",
        );
    }
    run_bounded_step_timed(
        "go_govulncheck",
        "govulncheck",
        &["./..."],
        root,
        timeout_ms,
        "`govulncheck ./...` found no reachable Go vulnerabilities",
        "`govulncheck ./...` detected reachable vulnerable dependencies.",
    )
}

fn run_nilaway_step(root: &Path, timeout_ms: u64) -> StepResult {
    if probe_tool("nilaway", "-help", root).is_none() {
        return missing_tool_step(
            "go_nilaway",
            "go install go.uber.org/nilaway/cmd/nilaway@latest",
        );
    }
    let mut res = run_bounded_step_timed(
        "go_nilaway",
        "nilaway",
        &["./..."],
        root,
        timeout_ms,
        "`nilaway ./...` proved zero nil-pointer dereference paths",
        "`nilaway ./...` detected potential nil-pointer panic paths.",
    );
    res.layer = Layer::RuntimeD2;
    res
}

fn run_capslock_step(root: &Path, timeout_ms: u64) -> StepResult {
    if probe_tool("capslock", "-h", root).is_none() {
        return missing_tool_step(
            "go_capslock",
            "go install github.com/google/capslock/cmd/capslock@latest",
        );
    }
    run_bounded_step_timed(
        "go_capslock",
        "capslock",
        &["-packages=./..."],
        root,
        timeout_ms,
        "`capslock -packages=./...` capability audit completed",
        "`capslock` capability analysis failed.",
    )
}
