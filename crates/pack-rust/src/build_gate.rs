//! Post-build D1 Rust verification steps (`fmt`, `clippy`, `test`, `doc`, `deny`, `machete`, `deslop-please`).

use std::path::Path;

use core_contract::types::{
    DefaultFeaturesMode, Lang, Layer, Phase, RepoConfig, RustFeatureSelection, Status, StepResult,
    TestCounts,
};
use core_io::{probe_tool, run_command_bounded, run_command_bounded_env};
use core_runner::pack::{FailFastMode, GateContext, missing_tool_step};
use core_scanner::walker::{discover_files, read_file_text};

const STEP_TIMEOUT_MS: u64 = 180_000;

/// Runs Rust D1 build verification checks honoring `--skip`, `--fail-fast`, and `deslop.toml` feature flags.
#[must_use]
pub fn run_rust_build_steps(ctx: &GateContext<'_>) -> Vec<StepResult> {
    let mut steps = Vec::new();

    type GateStepFn = fn(&GateContext<'_>) -> StepResult;
    let planned: &[(&str, GateStepFn)] = &[
        ("rust_fmt", run_fmt_step),
        ("rust_clippy", run_clippy_step),
        ("rust_test", run_test_step),
        ("rust_doc", run_doc_step),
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

    let aborted = ctx.fail_fast == FailFastMode::StopOnFailure
        && steps.iter().any(|s| s.status == Status::Fail);
    if !aborted
        && ctx.phase == Phase::PrePr
        && !ctx.skip_steps.iter().any(|s| s == "rust_kani")
        && repo_has_kani_proofs(ctx.root)
    {
        steps.push(run_kani_step(ctx));
    }

    steps
}

/// Returns true if any discovered Rust file contains a `#[kani::proof]` harness attribute.
#[must_use]
pub fn repo_has_kani_proofs(root: &Path) -> bool {
    let files = discover_files(root, &RepoConfig::default());
    files.iter().any(|f| {
        f.lang == Lang::Rust
            && !f.is_manifest
            && read_file_text(f)
                .is_some_and(|src| src.contains("#[kani::proof]") || src.contains("kani::proof)"))
    })
}

fn run_kani_step(ctx: &GateContext<'_>) -> StepResult {
    if probe_tool("cargo-kani", "--version", ctx.root).is_none() {
        return StepResult {
            name: "rust_kani".to_string(),
            layer: Layer::RuntimeD2,
            status: Status::Degraded,
            duration_ms: 0,
            summary: "Kani proof harnesses detected, but `cargo-kani` is not installed."
                .to_string(),
            details: vec![
                "Install: cargo install --locked kani-verifier && cargo kani setup".to_string(),
            ],
            test_counts: None,
        };
    }
    let mut res = run_cmd_step(
        "rust_kani",
        "cargo",
        &["kani", "--workspace"],
        ctx.root,
        "Kani bounded model-checking proofs verified cleanly",
        "Kani reported failing formal proof harnesses.",
    );
    res.layer = Layer::RuntimeD2;
    res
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

fn feature_args(cfg: &RepoConfig) -> Vec<String> {
    let mut out = Vec::new();
    match &cfg.rust_feature_selection {
        RustFeatureSelection::Default => {}
        RustFeatureSelection::AllFeatures => out.push("--all-features".to_string()),
        RustFeatureSelection::Selected {
            default_features,
            features,
        } => {
            if *default_features == DefaultFeaturesMode::DisableDefault {
                out.push("--no-default-features".to_string());
            }
            if !features.is_empty() {
                out.push("--features".to_string());
                out.push(features.join(","));
            }
        }
    }
    out
}

fn run_clippy_step(ctx: &GateContext<'_>) -> StepResult {
    let mut owned = vec![
        "clippy".to_string(),
        "--workspace".to_string(),
        "--all-targets".to_string(),
    ];
    owned.extend(feature_args(ctx.config));
    owned.extend(["--".to_string(), "-D".to_string(), "warnings".to_string()]);
    let refs: Vec<&str> = owned.iter().map(String::as_str).collect();
    run_cmd_step(
        "rust_clippy",
        "cargo",
        &refs,
        ctx.root,
        "Clippy passed with zero warnings",
        "Clippy reported warnings or errors — fix them before proceeding.",
    )
}

fn run_test_step(ctx: &GateContext<'_>) -> StepResult {
    let feat = feature_args(ctx.config);
    if probe_tool("cargo-nextest", "--version", ctx.root).is_some() {
        let mut nextest_args = vec![
            "nextest".to_string(),
            "run".to_string(),
            "--workspace".to_string(),
            "--no-tests=warn".to_string(),
        ];
        nextest_args.extend(feat.iter().cloned());
        let nextest_refs: Vec<&str> = nextest_args.iter().map(String::as_str).collect();
        let nextest = run_test_cmd_step(
            "rust_test",
            "cargo",
            &nextest_refs,
            ctx.root,
            "Workspace tests passed via cargo-nextest",
            "Tests failed via cargo-nextest.",
        );
        if nextest.status != Status::Pass {
            return nextest;
        }
        let mut doc_args = vec![
            "test".to_string(),
            "--workspace".to_string(),
            "--doc".to_string(),
        ];
        doc_args.extend(feat);
        let doc_refs: Vec<&str> = doc_args.iter().map(String::as_str).collect();
        let mut doc = run_test_cmd_step(
            "rust_test",
            "cargo",
            &doc_refs,
            ctx.root,
            "Workspace unit, integration, and doc tests passed cleanly",
            "Doctests failed.",
        );
        doc.duration_ms = doc.duration_ms.saturating_add(nextest.duration_ms);
        doc.test_counts = combine_test_counts(nextest.test_counts, doc.test_counts);
        return doc;
    }

    let mut test_args = vec!["test".to_string(), "--workspace".to_string()];
    test_args.extend(feat);
    let test_refs: Vec<&str> = test_args.iter().map(String::as_str).collect();
    run_test_cmd_step(
        "rust_test",
        "cargo",
        &test_refs,
        ctx.root,
        "All workspace unit, integration, and doc tests passed",
        "Cargo tests failed.",
    )
}

fn run_doc_step(ctx: &GateContext<'_>) -> StepResult {
    let mut doc_args = vec![
        "doc".to_string(),
        "--workspace".to_string(),
        "--no-deps".to_string(),
    ];
    doc_args.extend(feature_args(ctx.config));
    let refs: Vec<&str> = doc_args.iter().map(String::as_str).collect();
    run_cmd_step_env(
        "rust_doc",
        "cargo",
        &refs,
        &[("RUSTDOCFLAGS", "-D warnings")],
        ctx.root,
        "Rustdoc built cleanly with zero broken links or doc warnings",
        "Rustdoc reported broken intra-doc links or warnings (`RUSTDOCFLAGS=-D warnings`).",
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
            test_counts: None,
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
    run_cmd_step_env(name, program, args, &[], root, ok_summary, fail_summary)
}

fn run_cmd_step_env(
    name: &str,
    program: &str,
    args: &[&str],
    envs: &[(&str, &str)],
    root: &Path,
    ok_summary: &str,
    fail_summary: &str,
) -> StepResult {
    run_step_inner(
        name,
        program,
        args,
        envs,
        root,
        ok_summary,
        fail_summary,
        TestCountMode::Skip,
    )
}

fn run_test_cmd_step(
    name: &str,
    program: &str,
    args: &[&str],
    root: &Path,
    ok_summary: &str,
    fail_summary: &str,
) -> StepResult {
    run_step_inner(
        name,
        program,
        args,
        &[],
        root,
        ok_summary,
        fail_summary,
        TestCountMode::ParseCargo,
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TestCountMode {
    Skip,
    ParseCargo,
}

#[expect(
    clippy::too_many_arguments,
    reason = "Internal shared runner helper separating command invocation from test output parsing"
)]
fn run_step_inner(
    name: &str,
    program: &str,
    args: &[&str],
    envs: &[(&str, &str)],
    root: &Path,
    ok_summary: &str,
    fail_summary: &str,
    count_mode: TestCountMode,
) -> StepResult {
    match run_command_bounded_env(program, args, envs, root, STEP_TIMEOUT_MS) {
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
                    test_counts: None,
                }
            } else if out.exit_code == Some(0) {
                let test_counts = match count_mode {
                    TestCountMode::ParseCargo => parse_cargo_test_counts(&out.stdout, &out.stderr),
                    TestCountMode::Skip => None,
                };
                StepResult {
                    name: name.to_string(),
                    layer: Layer::BuildD1,
                    status: Status::Pass,
                    duration_ms: out.duration_ms,
                    summary: ok_summary.to_string(),
                    details: Vec::new(),
                    test_counts,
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
                    test_counts: None,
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
            test_counts: None,
        },
    }
}

fn combine_test_counts(a: Option<TestCounts>, b: Option<TestCounts>) -> Option<TestCounts> {
    match (a, b) {
        (None, None) => None,
        (Some(x), None) | (None, Some(x)) => Some(x),
        (Some(x), Some(y)) => Some(TestCounts {
            passed: x.passed.saturating_add(y.passed),
            ignored: x.ignored.saturating_add(y.ignored),
        }),
    }
}

/// Parses passed and ignored test counts from `cargo test` or `cargo nextest` output.
#[must_use]
pub(crate) fn parse_cargo_test_counts(stdout: &str, stderr: &str) -> Option<TestCounts> {
    let mut totals = TestCounts::default();
    let mut found = false;
    for raw_line in stdout.lines().chain(stderr.lines()) {
        let line = raw_line.trim();
        if line.starts_with("test result:") {
            if let Some(p) = extract_count_before(line, "passed") {
                totals.passed = totals.passed.saturating_add(p);
                found = true;
            }
            if let Some(ig) = extract_count_before(line, "ignored") {
                totals.ignored = totals.ignored.saturating_add(ig);
                found = true;
            }
        } else if line.contains("tests run:") && line.contains("passed") {
            if let Some(p) = extract_count_before(line, "passed") {
                totals.passed = totals.passed.saturating_add(p);
                found = true;
            }
            if let Some(sk) = extract_count_before(line, "skipped") {
                totals.ignored = totals.ignored.saturating_add(sk);
                found = true;
            }
        }
    }
    if found { Some(totals) } else { None }
}

fn extract_count_before(line: &str, keyword: &str) -> Option<usize> {
    let words: Vec<&str> = line.split_whitespace().collect();
    for pair in words.windows(2) {
        let label = pair[1].trim_end_matches([';', ',', '.']);
        if label == keyword
            && let Ok(n) = pair[0].parse::<usize>()
        {
            return Some(n);
        }
    }
    None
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cargo_test_and_nextest_counts() {
        let cargo_out = "\
test result: ok. 8 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 36 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.03s
";
        assert_eq!(
            parse_cargo_test_counts(cargo_out, ""),
            Some(TestCounts {
                passed: 44,
                ignored: 1
            })
        );

        let nextest_err = "     Summary [   0.421s] 47 tests run: 45 passed, 2 skipped\n";
        assert_eq!(
            parse_cargo_test_counts("", nextest_err),
            Some(TestCounts {
                passed: 45,
                ignored: 2
            })
        );
    }
}
