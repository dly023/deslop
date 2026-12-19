//! Language-agnostic D0 rules: secrets, file size, inline waivers, atomic writes, cryptic error copy, custom project rules, and crate DAG.

mod predicates;
pub use predicates::{extract_reason_attr, parse_inline_waiver_comment};

use std::collections::BTreeSet;
use std::path::Path;

use core_contract::types::{
    CustomRule, FileScope, Finding, Lang, Layer, RepoConfig, RuleSpec, Severity,
};
use core_ratchet::waiver::InlineWaiver;
use rayon::prelude::*;

use self::predicates::{
    TrivialWaiverPolicy, eval_inline_waiver, has_cryptic_error_literal, has_hardcoded_secret,
    has_non_atomic_secret_write,
};
use crate::dag::check_workspace_dag;
use crate::walker::{ScannedFile, read_file_text};
use crate::workspace_roots::path_glob_matches;

/// Canonical catalog of all language-agnostic `CORE_*` rules.
pub const CORE_RULES: &[RuleSpec] = &[
    RuleSpec {
        id: "CORE_HARDCODED_SECRET",
        lang: Lang::Agnostic,
        layer: Layer::StaticD0,
        default_severity: Severity::Error,
        summary: "Hardcoded API token or private key literal found in non-test code.",
        why: "Committed credentials leak to anyone with repository access and force emergency key rotation.",
        fix: "Read the secret from an environment variable or encrypted secret store instead of embedding it in source code.",
    },
    RuleSpec {
        id: "CORE_LARGE_FILE",
        lang: Lang::Agnostic,
        layer: Layer::StaticD0,
        default_severity: Severity::Warning,
        summary: "Production source file exceeds `max_prod_file_lines` in `deslop.toml` (default: 800 lines).",
        why: "Monolithic files accumulate unrelated responsibilities, slow reviews, and obscure bugs.",
        fix: "Split cohesive responsibilities into smaller focused modules under the same domain directory.",
    },
    RuleSpec {
        id: "CORE_TRIVIAL_WAIVER",
        lang: Lang::Agnostic,
        layer: Layer::StaticD0,
        default_severity: Severity::Error,
        summary: "Inline or project waiver lacks a concrete technical justification.",
        why: "Placeholder reasons like 'fix' or 'todo' turn waivers into silent rule bypasses without accountability.",
        fix: "Write a concrete explanation (>= 12 chars) naming the invariant or external constraint that makes this exception safe.",
    },
    RuleSpec {
        id: "CORE_NON_ATOMIC_SECRET_WRITE",
        lang: Lang::Agnostic,
        layer: Layer::StaticD0,
        default_severity: Severity::Error,
        summary: "Direct non-atomic write to a credential, token, or config file.",
        why: "A crash or power loss mid-write leaves a truncated or corrupted secret/config file on disk.",
        fix: "Write to a sibling temporary file in the same directory, flush/fsync to disk, and atomically rename into place.",
    },
    RuleSpec {
        id: "CORE_CRYPTIC_ERROR_COPY",
        lang: Lang::Agnostic,
        layer: Layer::StaticD0,
        default_severity: Severity::Warning,
        summary: "Error constructor emits a bare or vague message such as \"error\" or \"failed\".",
        why: "Vague error messages force operators and users to read source code to learn what failed or how to recover.",
        fix: "Rewrite the error message to state what failed, the relevant path/value, and what action fixes it.",
    },
    RuleSpec {
        id: "CORE_BOUNDARY_DAG",
        lang: Lang::Agnostic,
        layer: Layer::StaticD0,
        default_severity: Severity::Error,
        summary: "Workspace crate dependency violates layer ordering or introduces a dependency cycle.",
        why: "Upward or cyclic crate edges break modular architecture and cause unnecessary rebuild cascades.",
        fix: "Move shared contracts into a lower-layer crate matching `layer_order` in `deslop.toml` so dependencies only point downward without cycles.",
    },
    RuleSpec {
        id: "CORE_EXPIRED_WAIVER",
        lang: Lang::Agnostic,
        layer: Layer::StaticD0,
        default_severity: Severity::Error,
        summary: "Project waiver has passed its `expires_on` deadline.",
        why: "Expired exceptions allow temporary debt to silently stay permanently unfixed.",
        fix: "Resolve the underlying finding and delete the waiver entry from `.deslop/waivers.json`.",
    },
    RuleSpec {
        id: "CORE_STALE_WAIVER",
        lang: Lang::Agnostic,
        layer: Layer::StaticD0,
        default_severity: Severity::Warning,
        summary: "Project waiver matches zero findings or references a missing file.",
        why: "Dead waiver entries clutter verification receipts and risk masking future bugs at the same file path.",
        fix: "Remove unused entries from `.deslop/waivers.json`.",
    },
    RuleSpec {
        id: "CORE_GHA_TEMPLATE_INJECTION",
        lang: Lang::Agnostic,
        layer: Layer::StaticD0,
        default_severity: Severity::Error,
        summary: "GitHub Actions `run:` script directly interpolates untrusted `${{ github.event.* }}` input.",
        why: "Untrusted PR/issue titles, bodies, branch names, and comments execute arbitrary shell commands in CI runners.",
        fix: "Bind `${{ ... }}` to a step `env:` variable and reference it via quoted `\"$VAR\"` inside `run:`.",
    },
    RuleSpec {
        id: "CORE_GHA_UNSAFE_TRIGGER_OR_PERMS",
        lang: Lang::Agnostic,
        layer: Layer::StaticD0,
        default_severity: Severity::Warning,
        summary: "GitHub Actions workflow uses `permissions: write-all` or checks out untrusted PR head under `pull_request_target`.",
        why: "Excessive `GITHUB_TOKEN` permissions or running untrusted fork code in `pull_request_target` leaks repository write tokens and secrets.",
        fix: "Declare minimal `permissions` (`contents: read`) and avoid checking out `github.event.pull_request.head.*` under `pull_request_target`.",
    },
    RuleSpec {
        id: "CORE_GHA_TAR_MACOS_METADATA",
        lang: Lang::Agnostic,
        layer: Layer::StaticD0,
        default_severity: Severity::Warning,
        summary: "GitHub Actions workflow creates a `tar` archive without `COPYFILE_DISABLE=1` or `--no-mac-metadata`.",
        why: "On macOS runners, BSD `tar` embeds `._*` AppleDouble resource-fork files that pollute extracted archives and fail GNU/cross-platform checks.",
        fix: "Prefix the command with `COPYFILE_DISABLE=1 tar ...` or pass `--no-mac-metadata` (or set `COPYFILE_DISABLE: \"1\"` in step `env:`).",
    },
];

/// Output of scanning a workspace with language-agnostic rules.
#[derive(Debug, Clone, Default)]
pub struct CoreScanOutput {
    /// Active raw core findings (before applying valid waivers).
    pub findings: Vec<Finding>,
    /// Valid inline `deslop:allow` waivers discovered in files.
    pub inline_waivers: Vec<InlineWaiver>,
}

/// Scans discovered files for language-agnostic issues and inline waivers, plus workspace DAG boundaries.
#[must_use]
pub fn scan_core(root: &Path, files: &[ScannedFile], config: &RepoConfig) -> CoreScanOutput {
    scan_core_filtered(root, files, config, None)
}

/// Scans discovered files matching `lang_filter` for core D0 rules, inline waivers, and custom project rules.
#[must_use]
pub fn scan_core_filtered(
    root: &Path,
    files: &[ScannedFile],
    config: &RepoConfig,
    lang_filter: Option<Lang>,
) -> CoreScanOutput {
    let disabled: BTreeSet<&str> = config.disabled_rules.iter().map(String::as_str).collect();
    let targets: Vec<&ScannedFile> = files
        .iter()
        .filter(|f| should_scan_core_file(f, lang_filter, &config.custom_rules))
        .collect();

    let mut out = if targets.len() >= 8 {
        let per_file: Vec<CoreScanOutput> = targets
            .par_iter()
            .map(|file| scan_single_core_file(file, &disabled, config))
            .collect();
        let mut merged = CoreScanOutput::default();
        for mut item in per_file {
            merged.findings.append(&mut item.findings);
            merged.inline_waivers.append(&mut item.inline_waivers);
        }
        merged
    } else {
        let mut merged = CoreScanOutput::default();
        for file in targets {
            let mut item = scan_single_core_file(file, &disabled, config);
            merged.findings.append(&mut item.findings);
            merged.inline_waivers.append(&mut item.inline_waivers);
        }
        merged
    };

    if !disabled.contains("CORE_BOUNDARY_DAG")
        && matches!(lang_filter, None | Some(Lang::Agnostic | Lang::Rust))
    {
        out.findings.extend(check_workspace_dag(
            root,
            &config.layer_order,
            &config.crate_order,
            &config.isolated_layers,
        ));
    }

    out
}

fn should_scan_core_file(
    file: &ScannedFile,
    lang_filter: Option<Lang>,
    custom_rules: &[CustomRule],
) -> bool {
    let matches_filter = match lang_filter {
        None | Some(Lang::Agnostic) => true,
        Some(Lang::CrossWire) => matches!(file.lang, Lang::Rust | Lang::Go | Lang::TypeScript),
        Some(target) => file.lang == target,
    };
    if !matches_filter {
        return false;
    }
    if file.lang != Lang::Agnostic || file.is_manifest {
        return true;
    }
    is_scannable_agnostic_file(&file.rel_path)
        || custom_rules
            .iter()
            .any(|r| custom_rule_applies_to_file(r, file))
}

fn is_scannable_agnostic_file(rel: &str) -> bool {
    let name = rel.rsplit_once('/').map_or(rel, |(_, n)| n);
    if matches!(
        name,
        "Cargo.lock"
            | "go.sum"
            | "package-lock.json"
            | "pnpm-lock.yaml"
            | "yarn.lock"
            | "bun.lock"
            | "bun.lockb"
            | "Dockerfile"
            | "Makefile"
    ) {
        return name == "Dockerfile" || name == "Makefile";
    }
    if name == ".env" || name.starts_with(".env.") {
        return true;
    }
    let ext = name.rsplit_once('.').map_or("", |(_, e)| e);
    matches!(
        ext,
        "yml"
            | "yaml"
            | "toml"
            | "json"
            | "sh"
            | "bash"
            | "zsh"
            | "py"
            | "js"
            | "mjs"
            | "cjs"
            | "jsx"
            | "sql"
    )
}

fn custom_rule_applies_to_file(rule: &CustomRule, file: &ScannedFile) -> bool {
    if file.scope != FileScope::Production || file.is_manifest {
        return false;
    }
    if let Some(target_lang) = rule.lang
        && file.lang != target_lang
    {
        return false;
    }
    if let Some(ref glob) = rule.glob
        && !path_glob_matches(glob, &file.rel_path)
    {
        return false;
    }
    !rule
        .exclude_globs
        .iter()
        .any(|ex| path_glob_matches(ex, &file.rel_path))
}

fn scan_single_core_file(
    file: &ScannedFile,
    disabled: &BTreeSet<&str>,
    config: &RepoConfig,
) -> CoreScanOutput {
    let mut out = CoreScanOutput::default();
    let Some(content) = read_file_text(file) else {
        return out;
    };

    let active_custom: Vec<&CustomRule> = config
        .custom_rules
        .iter()
        .filter(|r| !disabled.contains(r.id.as_str()) && custom_rule_applies_to_file(r, file))
        .collect();

    let line_count = scan_file_lines(file, content, disabled, &active_custom, &mut out);
    if crate::gha::is_gha_workflow_path(&file.rel_path) {
        crate::gha::scan_gha_workflow(file, content, disabled, &mut out.findings);
    }

    let max_lines = config.max_lines_for(file.lang);
    if !disabled.contains("CORE_LARGE_FILE")
        && file.scope == FileScope::Production
        && !file.is_manifest
        && file.lang != Lang::Agnostic
        && line_count > max_lines
    {
        out.findings.push(core_finding(
            "CORE_LARGE_FILE",
            Severity::Warning,
            file,
            1,
            format!(
                "File '{}' has {} lines, exceeding the {} line limit.",
                file.rel_path, line_count, max_lines
            ),
            "Oversized files mix unrelated logic and slow both human comprehension and agent edits.",
            "Extract cohesive submodules so each file focuses on one clear responsibility.",
            &format!("total lines: {line_count}"),
        ));
    }

    out
}

fn scan_file_lines(
    file: &ScannedFile,
    content: &str,
    disabled: &BTreeSet<&str>,
    active_custom: &[&CustomRule],
    out: &mut CoreScanOutput,
) -> usize {
    let mut in_test_mod = false;
    let mut test_brace_depth = 0isize;
    let mut line_count = 0usize;
    let waiver_policy = if disabled.contains("CORE_TRIVIAL_WAIVER") {
        TrivialWaiverPolicy::Ignore
    } else {
        TrivialWaiverPolicy::EmitFinding
    };
    let check_secret = !disabled.contains("CORE_HARDCODED_SECRET") && file.scope != FileScope::Test;
    let check_write =
        !disabled.contains("CORE_NON_ATOMIC_SECRET_WRITE") && file.scope.is_production_code();
    let check_cryptic =
        !disabled.contains("CORE_CRYPTIC_ERROR_COPY") && file.scope == FileScope::Production;

    for (idx, raw_line) in content.lines().enumerate() {
        line_count = idx + 1;
        let line_no = line_count;
        let trimmed = raw_line.trim();

        if trimmed.contains("deslop:allow ")
            && let Some(outcome) =
                eval_inline_waiver(trimmed, &file.rel_path, file.lang, line_no, waiver_policy)
        {
            match outcome {
                Ok(w) => out.inline_waivers.push(w),
                Err(f) => out.findings.push(f),
            }
        }

        if file.lang == Lang::Rust {
            if trimmed.starts_with("#[cfg(test)]") || trimmed.starts_with("#[cfg(all(test") {
                in_test_mod = true;
                test_brace_depth = 0;
            }
            if in_test_mod {
                test_brace_depth += count_byte(trimmed, b'{') - count_byte(trimmed, b'}');
                if test_brace_depth <= 0 && trimmed.contains('}') {
                    in_test_mod = false;
                }
                continue;
            }
        }

        if trimmed.starts_with("//") || trimmed.starts_with('#') {
            continue;
        }

        if check_secret && has_hardcoded_secret(trimmed) {
            out.findings.push(core_finding(
                "CORE_HARDCODED_SECRET",
                Severity::Error,
                file,
                line_no,
                "Suspected hardcoded API secret or private key literal found in source code."
                    .to_string(),
                "Credentials checked into source control expose accounts and require immediate key revocation.",
                "Load the secret at runtime from an environment variable or secret manager.",
                "[redacted secret candidate]",
            ));
        }

        if check_write && has_non_atomic_secret_write(trimmed) {
            out.findings.push(core_finding(
                "CORE_NON_ATOMIC_SECRET_WRITE",
                Severity::Error,
                file,
                line_no,
                "Direct non-atomic write detected on a secret, token, or config path.".to_string(),
                "Truncating and writing directly leaves empty or half-written credentials if the process crashes.",
                "Write to a temporary file in the same directory, sync it, and rename atomically into place.",
                trimmed,
            ));
        }

        if check_cryptic && has_cryptic_error_literal(trimmed) {
            out.findings.push(core_finding(
                "CORE_CRYPTIC_ERROR_COPY",
                Severity::Warning,
                file,
                line_no,
                "Error message uses a generic placeholder like \"error\" or \"failed\" with no actionable context."
                    .to_string(),
                "Self-explanatory errors let users fix problems immediately instead of hunting through source code.",
                "Include what operation failed, which input caused it, and what step fixes it.",
                trimmed,
            ));
        }

        for rule in active_custom {
            if rule
                .forbid_patterns
                .iter()
                .any(|pat| trimmed.contains(pat.as_str()))
            {
                out.findings.push(core_finding(
                    &rule.id,
                    rule.severity,
                    file,
                    line_no,
                    rule.summary.clone(),
                    &rule.why,
                    &rule.fix,
                    trimmed,
                ));
            }
        }
    }

    line_count
}

#[expect(
    clippy::too_many_arguments,
    reason = "Shared internal constructor avoids repeating Finding struct literals across core rules"
)]
fn core_finding(
    rule_id: &str,
    severity: Severity,
    file: &ScannedFile,
    line: usize,
    what: String,
    why: &str,
    fix: &str,
    snippet: &str,
) -> Finding {
    Finding {
        rule_id: rule_id.to_string(),
        lang: file.lang,
        layer: Layer::StaticD0,
        severity,
        file: file.rel_path.clone(),
        line,
        what,
        why: why.to_string(),
        fix: fix.to_string(),
        snippet: snippet.to_string(),
    }
}

fn count_byte(line: &str, needle: u8) -> isize {
    isize::try_from(line.bytes().filter(|&b| b == needle).count()).unwrap_or(0)
}
