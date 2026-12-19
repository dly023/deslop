//! Post-build D1 Rust verification steps (`fmt`, `clippy`, `test`, `doc`, `deny`, `machete`, `deslop-please`) and target-triggered `rust_kani`.

mod helpers;
pub use helpers::{repo_has_kani_proofs, repo_has_semver_target};

use std::path::{Path, PathBuf};

use core_contract::types::{Layer, Phase, RepoConfig, Status, StepResult};
use core_io::{probe_tool, run_command_bounded};
use core_runner::pack::{FailFastMode, GateContext, missing_tool_step, resolve_gate_snapshot};
use core_runner::step_exec::{
    qualify_step_name, run_bounded_step_env_timed, run_bounded_step_timed, should_skip_step,
    step_from_command_output,
};

use self::helpers::{
    combine_test_counts, feature_args, files_have_kani_proofs, parse_cargo_test_counts,
};

/// Runs Rust D1 build verification checks across root or nested Cargo roots honoring `--skip`, `--fail-fast`, and `deslop.toml` settings.
#[must_use]
pub fn run_rust_build_steps(ctx: &GateContext<'_>) -> Vec<StepResult> {
    let snapshot = resolve_gate_snapshot(ctx);
    let rust_roots = snapshot.roots().rust_roots();
    let targets: Vec<(String, PathBuf)> = if rust_roots.is_empty() {
        vec![(String::new(), ctx.root.to_path_buf())]
    } else {
        rust_roots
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

    type GateStepFn = fn(&Path, &RepoConfig) -> StepResult;
    let planned: &[(&str, GateStepFn)] = &[
        ("rust_fmt", run_fmt_step),
        ("rust_clippy", run_clippy_step),
        ("rust_test", run_test_step),
        ("rust_doc", run_doc_step),
        ("rust_deny", run_deny_step),
        ("rust_machete", run_machete_step),
        ("rust_deslop_please", run_deslop_please_step),
    ];

    let mut steps = Vec::new();
    for (sub, target_root) in &targets {
        for (name, func) in planned {
            let qualified = qualify_step_name(name, sub);
            if should_skip_step(ctx.skip_steps, name, &qualified) {
                continue;
            }
            let mut res = func(target_root, ctx.config);
            res.name = qualified;
            let failed = res.status == Status::Fail;
            steps.push(res);
            if failed && ctx.fail_fast == FailFastMode::StopOnFailure {
                return steps;
            }
        }

        let kani_name = qualify_step_name("rust_kani", sub);
        if ctx.phase == Phase::PrePr
            && !should_skip_step(ctx.skip_steps, "rust_kani", &kani_name)
            && files_have_kani_proofs(snapshot.files(), sub)
        {
            let mut res = run_kani_step(target_root, ctx.config.gate_timeout_ms);
            res.name = kani_name;
            let failed = res.status == Status::Fail;
            steps.push(res);
            if failed && ctx.fail_fast == FailFastMode::StopOnFailure {
                return steps;
            }
        }

        let semver_name = qualify_step_name("rust_semver_checks", sub);
        if ctx.phase == Phase::PrePr
            && !should_skip_step(ctx.skip_steps, "rust_semver_checks", &semver_name)
            && repo_has_semver_target(target_root)
        {
            let mut res = run_semver_checks_step(target_root, ctx.config.gate_timeout_ms);
            res.name = semver_name;
            let failed = res.status == Status::Fail;
            steps.push(res);
            if failed && ctx.fail_fast == FailFastMode::StopOnFailure {
                return steps;
            }
        }
    }

    steps
}

fn run_semver_checks_step(root: &Path, timeout_ms: u64) -> StepResult {
    if probe_tool("cargo-semver-checks", "--version", root).is_none() {
        return missing_tool_step(
            "rust_semver_checks",
            "cargo install cargo-semver-checks --locked",
        );
    }
    run_bounded_step_timed(
        "rust_semver_checks",
        "cargo",
        &["semver-checks", "check-release"],
        root,
        timeout_ms,
        "Public library API passed semver compatibility checks",
        "cargo-semver-checks detected a semver-breaking public API change.",
    )
}

fn run_kani_step(root: &Path, timeout_ms: u64) -> StepResult {
    if probe_tool("cargo-kani", "--version", root).is_none() {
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
    let mut res = run_bounded_step_timed(
        "rust_kani",
        "cargo",
        &["kani", "--workspace"],
        root,
        timeout_ms,
        "Kani bounded model-checking proofs verified cleanly",
        "Kani reported failing formal proof harnesses.",
    );
    res.layer = Layer::RuntimeD2;
    res
}

fn run_fmt_step(root: &Path, cfg: &RepoConfig) -> StepResult {
    run_bounded_step_timed(
        "rust_fmt",
        "cargo",
        &["fmt", "--all", "--", "--check"],
        root,
        cfg.gate_timeout_ms,
        "All Rust files are properly formatted",
        "Formatting issues detected — run `cargo fmt --all` to fix them.",
    )
}

fn run_clippy_step(root: &Path, cfg: &RepoConfig) -> StepResult {
    let mut owned = vec![
        "clippy".to_string(),
        "--workspace".to_string(),
        "--all-targets".to_string(),
    ];
    owned.extend(feature_args(cfg));
    owned.extend(["--".to_string(), "-D".to_string(), "warnings".to_string()]);
    let refs: Vec<&str> = owned.iter().map(String::as_str).collect();
    run_bounded_step_timed(
        "rust_clippy",
        "cargo",
        &refs,
        root,
        cfg.gate_timeout_ms,
        "Clippy passed with zero warnings",
        "Clippy reported warnings or errors — fix them before proceeding.",
    )
}

fn run_test_step(root: &Path, cfg: &RepoConfig) -> StepResult {
    let feat = feature_args(cfg);
    if probe_tool("cargo-nextest", "--version", root).is_some() {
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
            root,
            cfg.gate_timeout_ms,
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
            root,
            cfg.gate_timeout_ms,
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
        root,
        cfg.gate_timeout_ms,
        "All workspace unit, integration, and doc tests passed",
        "Cargo tests failed.",
    )
}

fn run_doc_step(root: &Path, cfg: &RepoConfig) -> StepResult {
    let mut doc_args = vec![
        "doc".to_string(),
        "--workspace".to_string(),
        "--no-deps".to_string(),
    ];
    doc_args.extend(feature_args(cfg));
    let refs: Vec<&str> = doc_args.iter().map(String::as_str).collect();
    run_bounded_step_env_timed(
        "rust_doc",
        "cargo",
        &refs,
        &[("RUSTDOCFLAGS", "-D warnings")],
        root,
        cfg.gate_timeout_ms,
        "Rustdoc built cleanly with zero broken links or doc warnings",
        "Rustdoc reported broken intra-doc links or warnings (`RUSTDOCFLAGS=-D warnings`).",
    )
}

fn run_deny_step(root: &Path, cfg: &RepoConfig) -> StepResult {
    if !root.join("deny.toml").is_file() {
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
    if probe_tool("cargo-deny", "--version", root).is_none() {
        return missing_tool_step("rust_deny", "cargo install cargo-deny --locked");
    }
    run_bounded_step_timed(
        "rust_deny",
        "cargo",
        &["deny", "check"],
        root,
        cfg.gate_timeout_ms,
        "cargo-deny passed licenses, advisories, bans, and sources",
        "cargo-deny reported license, ban, or security issues.",
    )
}

fn run_machete_step(root: &Path, cfg: &RepoConfig) -> StepResult {
    if probe_tool("cargo-shear", "--version", root).is_some()
        || run_command_bounded("cargo", &["shear", "--version"], root, 2_000)
            .is_ok_and(|o| o.exit_code == Some(0))
    {
        return run_bounded_step_timed(
            "rust_machete",
            "cargo",
            &["shear"],
            root,
            cfg.gate_timeout_ms,
            "No unused Cargo dependencies found (cargo-shear)",
            "Unused dependencies found by cargo-shear — remove them to speed up builds.",
        );
    }
    if probe_tool("cargo-machete", "--version", root).is_none() {
        return missing_tool_step(
            "rust_machete",
            "cargo install cargo-shear --locked (or cargo-machete)",
        );
    }
    run_bounded_step_timed(
        "rust_machete",
        "cargo-machete",
        &["."],
        root,
        cfg.gate_timeout_ms,
        "No unused Cargo dependencies found",
        "Unused dependencies found in Cargo.toml — remove them to speed up builds.",
    )
}

fn run_deslop_please_step(root: &Path, cfg: &RepoConfig) -> StepResult {
    let available = run_command_bounded("deslop-please", &["--help"], root, 3_000)
        .is_ok_and(|out| out.exit_code == Some(0));
    if !available {
        return missing_tool_step("rust_deslop_please", "cargo install deslop-please --locked");
    }
    run_bounded_step_timed(
        "rust_deslop_please",
        "deslop-please",
        &[],
        root,
        cfg.gate_timeout_ms,
        "No module cycles, tangles, field leaks, shallow modules, wide dirs, or long files",
        "Structural architecture lints failed in deslop-please.",
    )
}

fn run_test_cmd_step(
    name: &str,
    program: &str,
    args: &[&str],
    root: &Path,
    timeout_ms: u64,
    ok_summary: &str,
    fail_summary: &str,
) -> StepResult {
    let outcome = run_command_bounded(program, args, root, timeout_ms);
    let counts = outcome
        .as_ref()
        .ok()
        .filter(|out| !out.timed_out && out.exit_code == Some(0))
        .and_then(|out| parse_cargo_test_counts(&out.stdout, &out.stderr));
    let mut step =
        step_from_command_output(name, program, timeout_ms, outcome, ok_summary, fail_summary);
    step.test_counts = counts;
    step
}
