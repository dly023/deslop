//! Pure Cargo feature-flag, test-count parsing, and target-detection helpers for `build_gate`.

use std::path::Path;

use core_contract::types::{
    DefaultFeaturesMode, Lang, RepoConfig, RustFeatureSelection, TestCounts,
};
use core_io::run_command_bounded;
use core_scanner::walker::{ScannedFile, discover_files, read_file_text};

/// Returns `true` if any discovered Rust file contains a `#[kani::proof]` harness attribute.
#[must_use]
pub fn repo_has_kani_proofs(root: &Path) -> bool {
    let files = discover_files(root, &RepoConfig::default());
    files_have_kani_proofs(&files, "")
}

/// Snapshot-aware check for `#[kani::proof]` harnesses inside `sub_prefix`.
pub(super) fn files_have_kani_proofs(files: &[ScannedFile], sub_prefix: &str) -> bool {
    let clean = sub_prefix.trim().trim_matches('/');
    let prefix = if clean.is_empty() {
        String::new()
    } else {
        format!("{clean}/")
    };
    files.iter().any(|f| {
        f.lang == Lang::Rust
            && !f.is_manifest
            && (prefix.is_empty() || f.rel_path.starts_with(&prefix))
            && read_file_text(f)
                .is_some_and(|src| src.contains("#[kani::proof]") || src.contains("kani::proof)"))
    })
}

/// Returns `true` if `root` is a publishable library crate (`src/lib.rs` without `publish = false`) with `v*` git tags.
#[must_use]
pub fn repo_has_semver_target(root: &Path) -> bool {
    if !root.join("src/lib.rs").is_file() {
        return false;
    }
    let Ok(toml_raw) = std::fs::read_to_string(root.join("Cargo.toml")) else {
        return false;
    };
    if toml_raw.contains("publish = false") {
        return false;
    }
    run_command_bounded("git", &["tag", "--list", "v*"], root, 2_000)
        .is_ok_and(|out| out.exit_code == Some(0) && !out.stdout.trim().is_empty())
}

pub(super) fn feature_args(cfg: &RepoConfig) -> Vec<String> {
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

pub(super) fn combine_test_counts(
    a: Option<TestCounts>,
    b: Option<TestCounts>,
) -> Option<TestCounts> {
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
