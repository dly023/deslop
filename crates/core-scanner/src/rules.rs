//! Language-agnostic D0 rules: secrets, file size, inline waivers, atomic writes, cryptic error copy, and crate DAG.

use std::collections::BTreeSet;
use std::path::Path;

use core_contract::types::{FileScope, Finding, Lang, Layer, RepoConfig, RuleSpec, Severity};
use core_ratchet::reason::validate_reason;
use core_ratchet::waiver::InlineWaiver;
use rayon::prelude::*;

use crate::dag::check_workspace_dag;
use crate::walker::{ScannedFile, read_file_text};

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
];

/// Output of scanning a workspace with language-agnostic rules.
#[derive(Debug, Clone, Default)]
pub struct CoreScanOutput {
    /// Active raw core findings (before applying valid waivers).
    pub findings: Vec<Finding>,
    /// Valid inline `deslop:allow` waivers discovered in files.
    pub inline_waivers: Vec<InlineWaiver>,
}

const SECRET_PREFIXES: &[&str] = &[
    "AKIA",
    "ghp_",
    "github_pat_",
    "sk-proj-",
    "sk-ant-",
    "xoxb-",
    "xoxp-",
];

const CRYPTIC_MESSAGES: &[&str] = &[
    "",
    "error",
    "failed",
    "fail",
    "invalid",
    "bad",
    "unknown",
    "unknown error",
    "something went wrong",
    "unexpected error",
    "internal error",
];

/// Scans discovered files for language-agnostic issues and inline waivers, plus workspace DAG boundaries.
#[must_use]
pub fn scan_core(root: &Path, files: &[ScannedFile], config: &RepoConfig) -> CoreScanOutput {
    let disabled: BTreeSet<&str> = config.disabled_rules.iter().map(String::as_str).collect();
    let mut out = if files.len() >= 8 {
        let per_file: Vec<CoreScanOutput> = files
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
        for file in files {
            let mut item = scan_single_core_file(file, &disabled, config);
            merged.findings.append(&mut item.findings);
            merged.inline_waivers.append(&mut item.inline_waivers);
        }
        merged
    };

    if !disabled.contains("CORE_BOUNDARY_DAG") {
        out.findings.extend(check_workspace_dag(
            root,
            &config.layer_order,
            &config.crate_order,
        ));
    }

    out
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
    let lines: Vec<&str> = content.lines().collect();

    if !disabled.contains("CORE_LARGE_FILE")
        && file.scope == FileScope::Production
        && !file.is_manifest
        && file.lang != Lang::Agnostic
        && lines.len() > config.max_prod_file_lines
    {
        out.findings.push(Finding {
            rule_id: "CORE_LARGE_FILE".to_string(),
            lang: file.lang,
            layer: Layer::StaticD0,
            severity: Severity::Warning,
            file: file.rel_path.clone(),
            line: 1,
            what: format!(
                "File '{}' has {} lines, exceeding the {} line limit.",
                file.rel_path,
                lines.len(),
                config.max_prod_file_lines
            ),
            why: "Oversized files mix unrelated logic and slow both human comprehension and agent edits.".to_string(),
            fix: "Extract cohesive submodules so each file focuses on one clear responsibility.".to_string(),
            snippet: format!("total lines: {}", lines.len()),
        });
    }

    scan_file_lines(file, &lines, disabled, &mut out);
    out
}

fn scan_file_lines(
    file: &ScannedFile,
    lines: &[&str],
    disabled: &BTreeSet<&str>,
    out: &mut CoreScanOutput,
) {
    let mut in_test_mod = false;
    let mut test_brace_depth = 0isize;

    for (idx, &raw_line) in lines.iter().enumerate() {
        let line_no = idx + 1;
        let trimmed = raw_line.trim();

        if let Some((rule, reason)) = parse_inline_waiver_comment(trimmed) {
            match validate_reason(&reason) {
                Ok(()) => out.inline_waivers.push(InlineWaiver {
                    rule,
                    file: file.rel_path.clone(),
                    line: line_no,
                    reason,
                }),
                Err(why) => {
                    if !disabled.contains("CORE_TRIVIAL_WAIVER") {
                        out.findings.push(Finding {
                            rule_id: "CORE_TRIVIAL_WAIVER".to_string(),
                            lang: file.lang,
                            layer: Layer::StaticD0,
                            severity: Severity::Error,
                            file: file.rel_path.clone(),
                            line: line_no,
                            what: format!("Inline waiver for '{rule}' has an insufficient reason: {why}"),
                            why: "Waivers without real explanations disable guardrails silently.".to_string(),
                            fix: format!("Update the comment to `// deslop:allow {rule} reason=\"<concrete technical reason >=12 chars>\"`."),
                            snippet: trimmed.to_string(),
                        });
                    }
                }
            }
        }

        if file.lang == Lang::Rust {
            if trimmed.starts_with("#[cfg(test)]") || trimmed.starts_with("#[cfg(all(test") {
                in_test_mod = true;
                test_brace_depth = 0;
            }
            if in_test_mod {
                test_brace_depth += count_char(trimmed, '{') - count_char(trimmed, '}');
                if test_brace_depth <= 0 && trimmed.contains('}') {
                    in_test_mod = false;
                }
                continue;
            }
        }

        let is_comment = trimmed.starts_with("//") || trimmed.starts_with('#');
        if is_comment {
            continue;
        }

        let is_prod_or_build = file.scope.is_production_code();
        if !disabled.contains("CORE_HARDCODED_SECRET")
            && file.scope != FileScope::Test
            && has_hardcoded_secret(trimmed)
        {
            out.findings.push(Finding {
                rule_id: "CORE_HARDCODED_SECRET".to_string(),
                lang: file.lang,
                layer: Layer::StaticD0,
                severity: Severity::Error,
                file: file.rel_path.clone(),
                line: line_no,
                what: "Suspected hardcoded API secret or private key literal found in source code.".to_string(),
                why: "Credentials checked into source control expose accounts and require immediate key revocation.".to_string(),
                fix: "Load the secret at runtime from an environment variable or secret manager.".to_string(),
                snippet: "[redacted secret candidate]".to_string(),
            });
        }

        if !disabled.contains("CORE_NON_ATOMIC_SECRET_WRITE")
            && is_prod_or_build
            && has_non_atomic_secret_write(trimmed)
        {
            out.findings.push(Finding {
                rule_id: "CORE_NON_ATOMIC_SECRET_WRITE".to_string(),
                lang: file.lang,
                layer: Layer::StaticD0,
                severity: Severity::Error,
                file: file.rel_path.clone(),
                line: line_no,
                what: "Direct non-atomic write detected on a secret, token, or config path.".to_string(),
                why: "Truncating and writing directly leaves empty or half-written credentials if the process crashes.".to_string(),
                fix: "Write to a temporary file in the same directory, sync it, and rename atomically into place.".to_string(),
                snippet: trimmed.to_string(),
            });
        }

        if !disabled.contains("CORE_CRYPTIC_ERROR_COPY")
            && file.scope == FileScope::Production
            && has_cryptic_error_literal(trimmed)
        {
            out.findings.push(Finding {
                rule_id: "CORE_CRYPTIC_ERROR_COPY".to_string(),
                lang: file.lang,
                layer: Layer::StaticD0,
                severity: Severity::Warning,
                file: file.rel_path.clone(),
                line: line_no,
                what: "Error message uses a generic placeholder like \"error\" or \"failed\" with no actionable context.".to_string(),
                why: "Self-explanatory errors let users fix problems immediately instead of hunting through source code.".to_string(),
                fix: "Include what operation failed, which input caused it, and what step fixes it.".to_string(),
                snippet: trimmed.to_string(),
            });
        }
    }
}

/// Parses `// deslop:allow <RULE_ID> reason="..."` from a real line comment (never doc comments or strings).
#[must_use]
pub fn parse_inline_waiver_comment(trimmed: &str) -> Option<(String, String)> {
    if trimmed.starts_with("///") || trimmed.starts_with("//!") {
        return None;
    }
    let comment_body = trimmed
        .strip_prefix("//")
        .or_else(|| trimmed.strip_prefix('#'))?
        .trim_start();
    let rest = comment_body.strip_prefix("deslop:allow ")?.trim();
    let mut parts = rest.splitn(2, char::is_whitespace);
    let rule = parts.next()?.trim();
    if rule.is_empty() {
        return None;
    }
    let after_rule = parts.next().unwrap_or("");
    let reason = extract_reason_attr(after_rule).unwrap_or_default();
    Some((rule.to_string(), reason))
}

/// Extracts `reason = "..."` from attribute or comment text.
#[must_use]
pub fn extract_reason_attr(text: &str) -> Option<String> {
    let idx = text.find("reason")?;
    let after_kw = text[idx + "reason".len()..].trim_start();
    let after_eq = after_kw.strip_prefix('=')?.trim_start();
    let after_quote = after_eq.strip_prefix('"')?;
    let mut out = String::new();
    let mut escaped = false;
    for ch in after_quote.chars() {
        if escaped {
            out.push(ch);
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if ch == '"' {
            return Some(out);
        } else {
            out.push(ch);
        }
    }
    None
}

fn count_char(line: &str, needle: char) -> isize {
    isize::try_from(line.chars().filter(|&c| c == needle).count()).unwrap_or(0)
}

fn has_hardcoded_secret(line: &str) -> bool {
    if !line.contains('"') && !line.contains('\'') {
        return false;
    }
    let mut in_quote: Option<char> = None;
    let mut escaped = false;
    let mut lit = String::new();
    for ch in line.chars() {
        if let Some(q) = in_quote {
            if escaped {
                lit.push(ch);
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == q {
                if literal_is_secret(&lit) {
                    return true;
                }
                lit.clear();
                in_quote = None;
            } else {
                lit.push(ch);
            }
        } else if ch == '"' || ch == '\'' {
            in_quote = Some(ch);
        }
    }
    false
}

fn literal_is_secret(lit: &str) -> bool {
    if lit.contains("-----BEGIN ") && lit.contains("PRIVATE KEY-----") {
        return true;
    }
    for prefix in SECRET_PREFIXES {
        let mut search_from = 0usize;
        while let Some(rel) = lit[search_from..].find(prefix) {
            let start = search_from + rel + prefix.len();
            let token_len = lit[start..]
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                .count();
            if token_len >= 12 {
                return true;
            }
            search_from = start;
        }
    }
    false
}

fn has_non_atomic_secret_write(line: &str) -> bool {
    let direct_write = line.contains("fs::write(")
        || line.contains("std::fs::write(")
        || line.contains("os.WriteFile(")
        || line.contains("writeFileSync(");
    if !direct_write {
        return false;
    }
    let lower = line.to_ascii_lowercase();
    [
        "secret",
        "token",
        "credential",
        "private_key",
        ".env",
        "waivers.json",
    ]
    .iter()
    .any(|kw| lower.contains(kw))
}

fn has_cryptic_error_literal(line: &str) -> bool {
    const CALLS: &[&str] = &[
        "bail!(",
        "anyhow!(",
        "Err(\"",
        "errors.New(\"",
        "fmt.Errorf(\"",
        "new Error(\"",
    ];
    for prefix in CALLS {
        if let Some(pos) = line.find(prefix) {
            let after = &line[pos + prefix.len()..];
            let lit_body = if prefix.ends_with('"') {
                after.split('"').next()
            } else if let Some(quoted) = after.trim_start().strip_prefix('"') {
                quoted.split('"').next()
            } else {
                None
            };
            if let Some(msg) = lit_body {
                let norm = msg.trim().trim_end_matches(['.', '!']).to_ascii_lowercase();
                if CRYPTIC_MESSAGES.contains(&norm.as_str()) {
                    return true;
                }
            }
        }
    }
    false
}
