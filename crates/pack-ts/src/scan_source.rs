//! Static D0 scanner for all 9 TypeScript `.ts` / `.tsx` production rules.

use core_contract::types::{CodeAssumptions, FileScope, Finding, Lang};
use core_ratchet::reason::validate_reason;
use core_runner::pack::PackScan;
use core_scanner::walker::{ScannedFile, read_file_text};
use rayon::prelude::*;

use crate::ast::{has_ts_safety_comment, scan_ts_ast};
use crate::rules_catalog::build_ts_finding;
use crate::strip::{has_ts_word, strip_ts_file};

/// Scans production `.ts`/`.tsx` files in one parallel pass returning findings and escape-hatch counts.
#[must_use]
pub fn scan_ts_sources(files: &[ScannedFile]) -> PackScan {
    let ts_files: Vec<&ScannedFile> = files
        .iter()
        .filter(|f| {
            f.lang == Lang::TypeScript && !f.is_manifest && f.scope == FileScope::Production
        })
        .collect();

    if ts_files.len() >= 8 {
        return ts_files
            .par_iter()
            .map(|file| scan_single_ts_file(file))
            .reduce(PackScan::default, merge_ts_scans);
    }

    let mut out = PackScan::default();
    for file in ts_files {
        out = merge_ts_scans(out, scan_single_ts_file(file));
    }
    out
}

fn merge_ts_scans(mut acc: PackScan, item: PackScan) -> PackScan {
    acc.findings.extend(item.findings);
    acc.assumptions.allow_attributes = acc
        .assumptions
        .allow_attributes
        .saturating_add(item.assumptions.allow_attributes);
    for (cap, count) in item.assumptions.capabilities {
        if count > 0 {
            let entry = acc.assumptions.capabilities.entry(cap).or_insert(0);
            *entry = entry.saturating_add(count);
        }
    }
    acc
}

fn scan_single_ts_file(file: &ScannedFile) -> PackScan {
    let Some(raw) = read_file_text(file) else {
        return PackScan::default();
    };
    let raw_lines: Vec<&str> = raw.lines().collect();
    let allow_attributes = raw_lines
        .iter()
        .filter(|l| {
            l.contains("@ts-ignore")
                || l.contains("@ts-expect-error")
                || l.contains("@ts-nocheck")
                || l.contains("eslint-disable")
        })
        .count();
    let mut capabilities = std::collections::BTreeMap::new();
    if raw.contains("child_process")
        || raw.contains("Bun.spawn")
        || raw.contains("fetch(")
        || raw.contains("WebSocket")
        || raw.contains("node:http")
        || raw.contains("node:net")
        || raw.contains("eval(")
        || raw.contains("new Function(")
    {
        for line in &raw_lines {
            let t = line.trim();
            if t.starts_with("//") {
                continue;
            }
            if t.contains("child_process") || t.contains("Bun.spawn(") {
                *capabilities.entry("exec".to_string()).or_insert(0) += 1;
            }
            if t.contains("fetch(")
                || t.contains("new WebSocket(")
                || t.contains("node:http")
                || t.contains("node:net")
            {
                *capabilities.entry("network".to_string()).or_insert(0) += 1;
            }
            if has_ts_word(t, "eval") && t.contains("eval(") || t.contains("new Function(") {
                *capabilities.entry("dynamic_eval".to_string()).or_insert(0) += 1;
            }
        }
    }
    let assumptions = CodeAssumptions {
        allow_attributes,
        capabilities,
        ..CodeAssumptions::default()
    };
    PackScan {
        findings: scan_ts_content(file, raw, &raw_lines),
        assumptions,
    }
}

pub(crate) fn scan_ts_content(file: &ScannedFile, raw: &str, raw_lines: &[&str]) -> Vec<Finding> {
    let mut findings = Vec::new();
    for (idx, raw_line) in raw_lines.iter().enumerate() {
        let trimmed = raw_line.trim();
        if has_unjustified_suppression(trimmed) {
            findings.push(build_ts_finding(
                "TS_SUPPRESSION_NO_REASON",
                &file.rel_path,
                idx + 1,
                trimmed,
            ));
        }
    }

    if let Some(ast_findings) = scan_ts_ast(file, raw, raw_lines) {
        findings.extend(ast_findings);
        findings.sort_by(|a, b| a.line.cmp(&b.line).then_with(|| a.rule_id.cmp(&b.rule_id)));
        return findings;
    }

    let stripped = strip_ts_file(raw);
    for (idx, code) in stripped.iter().enumerate() {
        let line_no = idx + 1;
        let raw_line = raw_lines.get(idx).copied().unwrap_or("").trim();

        if has_explicit_any(code) {
            findings.push(build_ts_finding(
                "TS_EXPLICIT_ANY",
                &file.rel_path,
                line_no,
                raw_line,
            ));
        }

        if is_empty_catch(&stripped, idx) {
            findings.push(build_ts_finding(
                "TS_EMPTY_CATCH",
                &file.rel_path,
                line_no,
                raw_line,
            ));
        }

        if is_redundant_catch(&stripped, idx) {
            findings.push(build_ts_finding(
                "TS_REDUNDANT_CATCH",
                &file.rel_path,
                line_no,
                raw_line,
            ));
        }

        if has_hardcoded_fallback_secret(raw_line) {
            findings.push(build_ts_finding(
                "TS_HARDCODED_FALLBACK_SECRET",
                &file.rel_path,
                line_no,
                raw_line,
            ));
        }

        if code.contains("console.log(") || code.contains("console.debug(") {
            findings.push(build_ts_finding(
                "TS_CONSOLE_IN_PROD",
                &file.rel_path,
                line_no,
                raw_line,
            ));
        }

        if code.contains("JSON.parse(JSON.stringify(") {
            findings.push(build_ts_finding(
                "TS_JSON_DEEP_CLONE",
                &file.rel_path,
                line_no,
                raw_line,
            ));
        }

        if has_sort_no_comparator(code) {
            findings.push(build_ts_finding(
                "TS_SORT_NO_COMPARATOR",
                &file.rel_path,
                line_no,
                raw_line,
            ));
        }

        if is_async_without_await(&stripped, idx) {
            findings.push(build_ts_finding(
                "TS_ASYNC_NO_AWAIT",
                &file.rel_path,
                line_no,
                raw_line,
            ));
        }

        if is_voided_promise(&stripped, idx) {
            findings.push(build_ts_finding(
                "TS_VOIDED_PROMISE",
                &file.rel_path,
                line_no,
                raw_line,
            ));
        }

        if (code.contains(" as unknown as ") || code.contains(" as any as "))
            && !has_ts_safety_comment(raw_lines, line_no)
        {
            findings.push(build_ts_finding(
                "TS_TYPE_LAUNDERING",
                &file.rel_path,
                line_no,
                raw_line,
            ));
        }
    }

    findings.sort_by(|a, b| a.line.cmp(&b.line).then_with(|| a.rule_id.cmp(&b.rule_id)));
    findings
}

fn is_redundant_catch(stripped: &[String], idx: usize) -> bool {
    let Some(code) = stripped.get(idx).map(|l| l.trim()) else {
        return false;
    };
    let Some(after_catch) = code.split_once("catch").map(|(_, rest)| rest.trim()) else {
        return false;
    };
    let Some(after_lparen) = after_catch.strip_prefix('(') else {
        return false;
    };
    let Some((binding_raw, after_rparen)) = after_lparen.split_once(')') else {
        return false;
    };
    let binding = binding_raw.split(':').next().unwrap_or("").trim();
    if binding.is_empty()
        || !binding
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'$')
    {
        return false;
    }
    let body = after_rparen.trim();
    let Some(inner) = body.strip_prefix('{').and_then(|s| s.strip_suffix('}')) else {
        return false;
    };
    let stmt = inner.trim().trim_end_matches(';').trim();
    let Some(thrown) = stmt.strip_prefix("throw").map(str::trim) else {
        return false;
    };
    thrown == binding
}

fn has_unjustified_suppression(raw_line: &str) -> bool {
    const DIRECTIVES: &[&str] = &[
        "@ts-ignore",
        "@ts-nocheck",
        "@ts-expect-error",
        "eslint-disable-next-line",
        "eslint-disable",
    ];
    for dir in DIRECTIVES {
        if let Some(pos) = raw_line.find(dir) {
            let after = raw_line[pos + dir.len()..].trim();
            let reason = after
                .strip_prefix("--")
                .or_else(|| after.strip_prefix(':'))
                .unwrap_or(after)
                .trim_end_matches("*/")
                .trim();
            if reason.is_empty() || validate_reason(reason).is_err() {
                return true;
            }
            return false;
        }
    }
    false
}

fn has_explicit_any(code: &str) -> bool {
    if code.contains(": any")
        && code
            .split(": any")
            .skip(1)
            .any(|tail| tail.is_empty() || !tail.as_bytes()[0].is_ascii_alphanumeric())
    {
        return true;
    }
    if code.contains(" as any")
        && code
            .split(" as any")
            .skip(1)
            .any(|tail| tail.is_empty() || !tail.as_bytes()[0].is_ascii_alphanumeric())
    {
        return true;
    }
    code.contains("<any>")
}

fn is_empty_catch(lines: &[String], start: usize) -> bool {
    let first = lines[start].trim();
    let Some(catch_pos) = first.find("catch") else {
        return false;
    };
    let tail = &first[catch_pos..];
    if !has_ts_word(tail, "catch") {
        return false;
    }
    let Some(open_rel) = tail.find('{') else {
        return false;
    };
    let after_open = &tail[open_rel + 1..];
    if let Some(close_pos) = after_open.find('}') {
        return after_open[..close_pos].trim().is_empty();
    }
    if !after_open.trim().is_empty() {
        return false;
    }
    for next in lines.iter().skip(start + 1).take(12) {
        let t = next.trim();
        if t.is_empty() {
            continue;
        }
        return t == "}";
    }
    false
}

fn has_hardcoded_fallback_secret(raw_line: &str) -> bool {
    let upper = raw_line.to_ascii_uppercase();
    let has_env = raw_line.contains("process.env.")
        || raw_line.contains("Bun.env.")
        || raw_line.contains("import.meta.env.");
    if !has_env {
        return false;
    }
    let secret_kw = ["SECRET", "TOKEN", "API_KEY", "PASSWORD", "JWT", "AUTH_KEY"]
        .iter()
        .any(|kw| upper.contains(kw));
    if !secret_kw {
        return false;
    }
    has_non_empty_fallback_literal(raw_line)
}

fn has_non_empty_fallback_literal(raw_line: &str) -> bool {
    for op in ["||", "??"] {
        let mut from = 0usize;
        while let Some(rel) = raw_line[from..].find(op) {
            let after = raw_line[from + rel + op.len()..].trim_start();
            let mut chars = after.chars();
            if let Some(quote) = chars.next().filter(|&c| c == '"' || c == '\'') {
                let mut escaped = false;
                let mut body = String::new();
                for ch in chars {
                    if escaped {
                        body.push(ch);
                        escaped = false;
                    } else if ch == '\\' {
                        escaped = true;
                    } else if ch == quote {
                        if !body.trim().is_empty() {
                            return true;
                        }
                        break;
                    } else {
                        body.push(ch);
                    }
                }
            }
            from += rel + op.len();
        }
    }
    false
}

fn has_sort_no_comparator(code: &str) -> bool {
    let mut from = 0usize;
    while let Some(rel) = code[from..].find(".sort(") {
        let after = code[from + rel + ".sort(".len()..].trim_start();
        if after.starts_with(')') {
            return true;
        }
        from += rel + 6;
    }
    false
}

fn is_async_without_await(lines: &[String], start: usize) -> bool {
    let first = lines[start].trim();
    let is_async_fn = (has_ts_word(first, "async") && has_ts_word(first, "function"))
        || (has_ts_word(first, "async") && first.contains("=>") && first.contains('{'));
    if !is_async_fn || !first.contains('{') {
        return false;
    }
    let mut depth = 0isize;
    let mut saw_open = false;
    let mut saw_await = false;
    for l in lines.iter().skip(start).take(120) {
        if has_ts_word(l, "await") {
            saw_await = true;
        }
        for ch in l.chars() {
            if ch == '{' {
                depth += 1;
                saw_open = true;
            } else if ch == '}' {
                depth -= 1;
            }
        }
        if saw_open && depth <= 0 {
            return !saw_await;
        }
    }
    false
}

fn is_voided_promise(lines: &[String], start: usize) -> bool {
    let trimmed = lines[start].trim();
    let Some(pos) = trimmed.find("void ") else {
        return false;
    };
    let word_ok = pos == 0 || !trimmed.as_bytes()[pos - 1].is_ascii_alphanumeric();
    if !word_ok {
        return false;
    }
    let after = trimmed[pos + "void ".len()..].trim_start();
    let starts_expr = after
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_');
    if !starts_expr || !after.contains('(') {
        return false;
    }
    if trimmed.contains(".catch(") {
        return false;
    }
    if trimmed.ends_with(';') {
        return true;
    }
    for next in lines.iter().skip(start + 1).take(10) {
        let next_trim = next.trim();
        if next_trim.is_empty() {
            continue;
        }
        if next_trim.contains(".catch(") {
            return false;
        }
        if next_trim.ends_with(';') || (!next_trim.starts_with('.') && !next_trim.starts_with(')'))
        {
            break;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use core_scanner::walker::new_scanned_file;

    #[test]
    fn falls_back_to_lexical_when_ts_syntax_is_invalid() {
        let broken = "export async function broken( {\n  try { a(); } catch (e) {}\n";
        let file = new_scanned_file(
            "src/broken.ts".to_string(),
            "src/broken.ts".into(),
            Lang::TypeScript,
            FileScope::Production,
        );
        let raw_lines: Vec<&str> = broken.lines().collect();
        let hits = scan_ts_content(&file, broken, &raw_lines);
        assert!(hits.iter().any(|f| f.rule_id == "TS_EMPTY_CATCH"));
    }
}
