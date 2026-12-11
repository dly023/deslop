//! Static D0 scanner for the 8 Go `.go` source rules.

use core_contract::types::{FileScope, Finding, Lang};
use core_scanner::walker::{ScannedFile, read_file_text};
use rayon::prelude::*;

use crate::ast::scan_go_ast;
use crate::rules_catalog::build_go_finding;
use crate::strip::{GoStrippedLine, has_go_word, strip_go_file};

/// Scans production `.go` files across all 8 Go source rules.
#[must_use]
pub fn scan_go_sources(files: &[ScannedFile]) -> Vec<Finding> {
    let go_files: Vec<&ScannedFile> = files
        .iter()
        .filter(|f| f.lang == Lang::Go && !f.is_manifest && f.scope == FileScope::Production)
        .collect();

    if go_files.len() >= 8 {
        return go_files
            .par_iter()
            .map(|file| scan_single_go_file(file))
            .collect::<Vec<Vec<Finding>>>()
            .into_iter()
            .flatten()
            .collect();
    }

    let mut out = Vec::new();
    for file in go_files {
        out.extend(scan_single_go_file(file));
    }
    out
}

fn scan_single_go_file(file: &ScannedFile) -> Vec<Finding> {
    let Some(raw) = read_file_text(file) else {
        return Vec::new();
    };
    let raw_lines: Vec<&str> = raw.lines().collect();
    scan_go_content(file, raw, &raw_lines)
}

pub(crate) fn scan_go_content(file: &ScannedFile, raw: &str, raw_lines: &[&str]) -> Vec<Finding> {
    if let Some(ast_findings) = scan_go_ast(file, raw, raw_lines) {
        return ast_findings;
    }
    let stripped = strip_go_file(raw);
    let is_main_pkg = stripped
        .iter()
        .any(|l| l.code.trim().starts_with("package main"));

    let full_code: String = stripped
        .iter()
        .map(|l| l.code.as_str())
        .collect::<Vec<_>>()
        .join("\n");

    let mut findings = Vec::new();
    let mut pipe_line: Option<(usize, String)> = None;

    for (idx, line) in stripped.iter().enumerate() {
        let line_no = idx + 1;
        let code = line.code.as_str();
        let trimmed = code.trim();
        let raw_line = raw_lines.get(idx).copied().unwrap_or("").trim();

        if has_ignored_assign(trimmed) {
            findings.push(build_go_finding(
                "GO_IGNORED_ERROR",
                &file.rel_path,
                line_no,
                raw_line,
            ));
        }

        if !is_main_pkg && has_go_word(code, "panic") && code.contains("panic(") {
            findings.push(build_go_finding(
                "GO_PROD_PANIC",
                &file.rel_path,
                line_no,
                raw_line,
            ));
        }

        if line.in_http_handler && code.contains("context.Background(") {
            findings.push(build_go_finding(
                "GO_BG_CONTEXT_IN_HANDLER",
                &file.rel_path,
                line_no,
                raw_line,
            ));
        }

        if code.contains("http.Get(")
            || code.contains("http.Post(")
            || code.contains("http.Head(")
            || code.contains("http.DefaultClient")
        {
            findings.push(build_go_finding(
                "GO_HTTP_DEFAULT_CLIENT",
                &file.rel_path,
                line_no,
                raw_line,
            ));
        }

        if has_sql_concat(code) {
            findings.push(build_go_finding(
                "GO_SQL_STRING_CONCAT",
                &file.rel_path,
                line_no,
                raw_line,
            ));
        }

        if (code.contains(".StdoutPipe()") || code.contains(".StderrPipe()")) && pipe_line.is_none()
        {
            pipe_line = Some((line_no, raw_line.to_string()));
        }

        if line.in_for_loop && has_go_word(trimmed, "defer") {
            findings.push(build_go_finding(
                "GO_DEFER_IN_LOOP",
                &file.rel_path,
                line_no,
                raw_line,
            ));
        }

        if is_silent_recover(code) {
            findings.push(build_go_finding(
                "GO_SILENT_RECOVER",
                &file.rel_path,
                line_no,
                raw_line,
            ));
        }
    }

    if let Some((line_no, snip)) = pipe_line
        && full_code.contains(".Start(")
        && !pipe_is_consumed(&stripped)
    {
        findings.push(build_go_finding(
            "GO_UNREAD_CMD_PIPE",
            &file.rel_path,
            line_no,
            &snip,
        ));
    }

    findings
}

fn has_ignored_assign(trimmed: &str) -> bool {
    for pat in ["_ =", "_, _ ="] {
        let mut from = 0usize;
        while let Some(rel) = trimmed[from..].find(pat) {
            let start = from + rel;
            let prev_ok =
                start == 0 || matches!(trimmed.as_bytes()[start - 1], b' ' | b'\t' | b'{' | b';');
            if prev_ok {
                return true;
            }
            from = start + 1;
        }
    }
    false
}

fn has_sql_concat(code: &str) -> bool {
    const CALLS: &[&str] = &[
        ".Query(",
        ".QueryRow(",
        ".Exec(",
        ".QueryContext(",
        ".QueryRowContext(",
        ".ExecContext(",
    ];
    let has_call = CALLS.iter().any(|c| code.contains(c));
    has_call && (code.contains("fmt.Sprintf(") || code.contains(" + "))
}

fn is_silent_recover(code: &str) -> bool {
    let trimmed = code.trim();
    trimmed == "recover()" || trimmed == "recover();"
}

fn pipe_is_consumed(lines: &[GoStrippedLine]) -> bool {
    lines.iter().any(|l| {
        let c = l.code.as_str();
        c.contains("io.ReadAll(")
            || c.contains("io.Copy(")
            || c.contains("bufio.NewScanner(")
            || c.contains(".Read(")
            || c.contains(".Output(")
            || c.contains(".CombinedOutput(")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use core_scanner::walker::new_scanned_file;

    #[test]
    fn falls_back_to_lexical_when_go_syntax_is_invalid() {
        let broken = "package bad\nfunc Broken( {\n    panic(\"boom\")\n";
        let file = new_scanned_file(
            "pkg/bad/broken.go".to_string(),
            "pkg/bad/broken.go".into(),
            Lang::Go,
            FileScope::Production,
        );
        let raw_lines: Vec<&str> = broken.lines().collect();
        let hits = scan_go_content(&file, broken, &raw_lines);
        assert!(hits.iter().any(|f| f.rule_id == "GO_PROD_PANIC"));
    }
}
