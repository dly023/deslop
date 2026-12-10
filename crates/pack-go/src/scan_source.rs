//! Static D0 scanner for the 8 Go `.go` source rules.

use core_contract::types::{FileScope, Finding, Lang, Layer, Severity};
use core_scanner::walker::{ScannedFile, read_file_text};

use crate::rules_catalog::GO_RULES;
use crate::strip::{GoStrippedLine, has_go_word, strip_go_file};

/// Scans production `.go` files across all 8 Go source rules.
#[must_use]
pub fn scan_go_sources(files: &[ScannedFile]) -> Vec<Finding> {
    let go_files: Vec<&ScannedFile> = files
        .iter()
        .filter(|f| f.lang == Lang::Go && !f.is_manifest && f.scope == FileScope::Production)
        .collect();

    if go_files.len() >= 8 {
        let workers = std::thread::available_parallelism()
            .map(std::num::NonZeroUsize::get)
            .unwrap_or(4)
            .min(go_files.len());
        let chunk_size = go_files.len().div_ceil(workers);
        let mut all = Vec::new();
        std::thread::scope(|scope| {
            let handles: Vec<_> = go_files
                .chunks(chunk_size)
                .map(|chunk| {
                    scope.spawn(move || {
                        let mut local = Vec::new();
                        for file in chunk {
                            local.extend(scan_single_go_file(file));
                        }
                        local
                    })
                })
                .collect();
            for h in handles {
                if let Ok(mut items) = h.join() {
                    all.append(&mut items);
                }
            }
        });
        return all;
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
            findings.push(go_finding("GO_IGNORED_ERROR", file, line_no, raw_line));
        }

        if !is_main_pkg && has_go_word(code, "panic") && code.contains("panic(") {
            findings.push(go_finding("GO_PROD_PANIC", file, line_no, raw_line));
        }

        if line.in_http_handler && code.contains("context.Background(") {
            findings.push(go_finding(
                "GO_BG_CONTEXT_IN_HANDLER",
                file,
                line_no,
                raw_line,
            ));
        }

        if code.contains("http.Get(")
            || code.contains("http.Post(")
            || code.contains("http.Head(")
            || code.contains("http.DefaultClient")
        {
            findings.push(go_finding(
                "GO_HTTP_DEFAULT_CLIENT",
                file,
                line_no,
                raw_line,
            ));
        }

        if has_sql_concat(code) {
            findings.push(go_finding("GO_SQL_STRING_CONCAT", file, line_no, raw_line));
        }

        if (code.contains(".StdoutPipe()") || code.contains(".StderrPipe()")) && pipe_line.is_none()
        {
            pipe_line = Some((line_no, raw_line.to_string()));
        }

        if line.in_for_loop && has_go_word(trimmed, "defer") {
            findings.push(go_finding("GO_DEFER_IN_LOOP", file, line_no, raw_line));
        }

        if is_silent_recover(code) {
            findings.push(go_finding("GO_SILENT_RECOVER", file, line_no, raw_line));
        }
    }

    if let Some((line_no, snip)) = pipe_line
        && full_code.contains(".Start(")
        && !pipe_is_consumed(&stripped)
    {
        findings.push(go_finding("GO_UNREAD_CMD_PIPE", file, line_no, &snip));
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

fn go_finding(rule_id: &str, file: &ScannedFile, line: usize, snippet: &str) -> Finding {
    let spec = GO_RULES.iter().find(|r| r.id == rule_id);
    let (severity, what, why, fix) = match spec {
        Some(s) => (
            s.default_severity,
            s.summary.to_string(),
            s.why.to_string(),
            s.fix.to_string(),
        ),
        None => (
            Severity::Warning,
            format!("Go static finding '{rule_id}'."),
            "Static verification flagged this pattern.".to_string(),
            "Fix the flagged Go expression cleanly.".to_string(),
        ),
    };
    Finding {
        rule_id: rule_id.to_string(),
        lang: Lang::Go,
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
