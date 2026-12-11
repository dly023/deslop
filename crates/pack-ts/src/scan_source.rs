//! Static D0 scanner for all 9 TypeScript `.ts` / `.tsx` production rules.

use core_contract::types::{FileScope, Finding, Lang};
use core_ratchet::reason::validate_reason;
use core_scanner::walker::{ScannedFile, read_file_text};
use rayon::prelude::*;

use crate::ast::scan_ts_ast;
use crate::rules_catalog::build_ts_finding;
use crate::strip::{has_ts_word, strip_ts_file};

/// Scans production `.ts`/`.tsx` files across all 9 TypeScript rules.
#[must_use]
pub fn scan_ts_sources(files: &[ScannedFile]) -> Vec<Finding> {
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
            .collect::<Vec<Vec<Finding>>>()
            .into_iter()
            .flatten()
            .collect();
    }

    let mut out = Vec::new();
    for file in ts_files {
        out.extend(scan_single_ts_file(file));
    }
    out
}

fn scan_single_ts_file(file: &ScannedFile) -> Vec<Finding> {
    let Some(raw) = read_file_text(file) else {
        return Vec::new();
    };
    let raw_lines: Vec<&str> = raw.lines().collect();
    scan_ts_content(file, raw, &raw_lines)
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
        findings.sort_by_key(|f| (f.line, f.rule_id.clone()));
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
    }

    findings.sort_by_key(|f| (f.line, f.rule_id.clone()));
    findings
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
            if let Some(quote) = after.chars().next().filter(|&c| c == '"' || c == '\'') {
                let mut escaped = false;
                let mut body = String::new();
                for ch in after[1..].chars() {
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
