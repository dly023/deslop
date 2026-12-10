//! `Cargo.toml` manifest D0 scanner for all 5 Cargo rules.

use std::fs;
use std::path::Path;

use core_contract::types::{Finding, Lang, Layer, Severity};
use core_scanner::walker::ScannedFile;

use crate::rules_catalog::RUST_RULES;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CrateKind {
    BinaryOnly,
    Library,
}

/// Scans `Cargo.toml` manifests for unpinned git deps, wildcard versions, `tokio` full, `openssl-sys`, and disabled overflow checks.
#[must_use]
pub fn scan_cargo_manifests(_root: &Path, files: &[ScannedFile]) -> Vec<Finding> {
    let mut findings = Vec::new();
    for file in files {
        if file.lang != Lang::Rust || !file.is_manifest {
            continue;
        }
        let Ok(raw) = fs::read_to_string(&file.abs_path) else {
            continue;
        };
        let is_lib_crate = file
            .abs_path
            .parent()
            .is_some_and(|dir| dir.join("src/lib.rs").is_file())
            || raw.contains("\n[lib]")
            || raw.starts_with("[lib]");
        let kind = if is_lib_crate {
            CrateKind::Library
        } else {
            CrateKind::BinaryOnly
        };
        scan_single_manifest(file, &raw, kind, &mut findings);
    }
    findings
}

fn scan_single_manifest(
    file: &ScannedFile,
    raw: &str,
    crate_kind: CrateKind,
    findings: &mut Vec<Finding>,
) {
    let lines: Vec<&str> = raw.lines().collect();
    let mut section = String::new();
    let mut idx = 0usize;

    while idx < lines.len() {
        let no_comment = strip_toml_comment(lines[idx]).trim();
        if no_comment.is_empty() {
            idx += 1;
            continue;
        }
        if no_comment.starts_with('[') && no_comment.ends_with(']') {
            section = no_comment[1..no_comment.len() - 1].trim().to_string();
            if is_dependency_section(&section)
                && let Some(sub_crate) = section_subtable_crate(&section)
                && (sub_crate == "openssl" || sub_crate == "openssl-sys")
            {
                findings.push(manifest_finding(
                    "RUST_OPENSSL_SYS_DEP",
                    file,
                    idx + 1,
                    no_comment,
                ));
            }
            idx += 1;
            continue;
        }

        let start_line = idx + 1;
        let mut block = no_comment.to_string();
        while has_unclosed_delims(&block) && idx + 1 < lines.len() {
            idx += 1;
            let next_clean = strip_toml_comment(lines[idx]).trim();
            block.push(' ');
            block.push_str(next_clean);
        }

        if section.starts_with("profile.")
            && let Some((lhs, rhs)) = block.split_once('=')
            && lhs.trim() == "overflow-checks"
            && rhs.trim() == "false"
        {
            findings.push(manifest_finding(
                "RUST_OVERFLOW_CHECKS_DISABLED",
                file,
                start_line,
                &block,
            ));
        }

        if is_dependency_section(&section)
            && let Some((lhs, rhs)) = block.split_once('=')
        {
            let dep_key = lhs.trim();
            let rhs_trim = rhs.trim();
            let subtable_crate = section_subtable_crate(&section);
            let effective_crate = subtable_crate.unwrap_or(dep_key);

            if ((subtable_crate.is_some() && dep_key == "git")
                || (rhs_trim.contains("git") && contains_kv(&block, "git")))
                && !contains_kv(&block, "rev")
                && !contains_kv(&block, "tag")
            {
                findings.push(manifest_finding(
                    "RUST_UNPINNED_GIT_DEP",
                    file,
                    start_line,
                    &block,
                ));
            }

            if (subtable_crate.is_some() && dep_key == "version" && is_wildcard_str(rhs_trim))
                || is_wildcard_dep(rhs_trim)
            {
                findings.push(manifest_finding(
                    "RUST_WILDCARD_DEP_VERSION",
                    file,
                    start_line,
                    &block,
                ));
            }

            if crate_kind == CrateKind::Library
                && effective_crate == "tokio"
                && (block.contains("\"full\"") || block.contains("'full'"))
            {
                findings.push(manifest_finding(
                    "RUST_TOKIO_FULL_IN_LIB",
                    file,
                    start_line,
                    &block,
                ));
            }

            if subtable_crate.is_none()
                && (effective_crate == "openssl" || effective_crate == "openssl-sys")
            {
                findings.push(manifest_finding(
                    "RUST_OPENSSL_SYS_DEP",
                    file,
                    start_line,
                    &block,
                ));
            }
        }

        idx += 1;
    }
}

fn is_dependency_section(section: &str) -> bool {
    section == "dependencies"
        || section == "dev-dependencies"
        || section == "build-dependencies"
        || section == "workspace.dependencies"
        || section.ends_with(".dependencies")
        || section.starts_with("dependencies.")
        || section.starts_with("dev-dependencies.")
        || section.starts_with("build-dependencies.")
        || section.starts_with("workspace.dependencies.")
}

fn section_subtable_crate(section: &str) -> Option<&str> {
    for prefix in [
        "dependencies.",
        "dev-dependencies.",
        "build-dependencies.",
        "workspace.dependencies.",
    ] {
        if let Some(rest) = section.strip_prefix(prefix) {
            return Some(rest.split('.').next().unwrap_or(rest));
        }
    }
    None
}

fn contains_kv(block: &str, key: &str) -> bool {
    block.split([',', '{', '}']).any(|seg| {
        seg.split_once('=')
            .is_some_and(|(lhs, _)| lhs.trim() == key)
    })
}

fn is_wildcard_str(rhs: &str) -> bool {
    rhs == "\"*\"" || rhs == "'*'"
}

fn is_wildcard_dep(rhs: &str) -> bool {
    is_wildcard_str(rhs)
        || contains_version_wildcard(rhs, "\"*\"")
        || contains_version_wildcard(rhs, "'*'")
}

fn contains_version_wildcard(rhs: &str, star: &str) -> bool {
    rhs.split([',', '{', '}']).any(|seg| {
        seg.split_once('=')
            .is_some_and(|(lhs, val)| lhs.trim() == "version" && val.trim() == star)
    })
}

fn strip_toml_comment(line: &str) -> &str {
    let mut in_double = false;
    let mut in_single = false;
    let mut escaped = false;
    for (idx, ch) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if in_double {
            if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_double = false;
            }
        } else if in_single {
            if ch == '\'' {
                in_single = false;
            }
        } else if ch == '"' {
            in_double = true;
        } else if ch == '\'' {
            in_single = true;
        } else if ch == '#' {
            return &line[..idx];
        }
    }
    line
}

fn has_unclosed_delims(text: &str) -> bool {
    let mut braces = 0isize;
    let mut brackets = 0isize;
    let mut in_double = false;
    let mut in_single = false;
    let mut escaped = false;
    for ch in text.chars() {
        if escaped {
            escaped = false;
            continue;
        }
        if in_double {
            if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_double = false;
            }
        } else if in_single {
            if ch == '\'' {
                in_single = false;
            }
        } else if ch == '"' {
            in_double = true;
        } else if ch == '\'' {
            in_single = true;
        } else if ch == '{' {
            braces += 1;
        } else if ch == '}' {
            braces -= 1;
        } else if ch == '[' {
            brackets += 1;
        } else if ch == ']' {
            brackets -= 1;
        }
    }
    braces > 0 || brackets > 0
}

fn manifest_finding(rule_id: &str, file: &ScannedFile, line: usize, snippet: &str) -> Finding {
    let spec = RUST_RULES.iter().find(|r| r.id == rule_id);
    let (severity, what, why, fix) = match spec {
        Some(s) => (
            s.default_severity,
            s.summary.to_string(),
            s.why.to_string(),
            s.fix.to_string(),
        ),
        None => (
            Severity::Warning,
            format!("Cargo manifest finding '{rule_id}'."),
            "Manifest check flagged this dependency or profile entry.".to_string(),
            "Fix the flagged Cargo.toml field.".to_string(),
        ),
    };
    Finding {
        rule_id: rule_id.to_string(),
        lang: Lang::Rust,
        layer: Layer::StaticD0,
        severity,
        file: file.rel_path.clone(),
        line,
        what,
        why,
        fix,
        snippet: snippet.to_string(),
    }
}
