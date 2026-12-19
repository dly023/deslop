//! Static D0 scanner for the Go `.go` source rules.

use core_contract::types::{CodeAssumptions, FileScope, Finding, Lang, RepoConfig};
use core_runner::pack::PackScan;
use core_scanner::walker::{ScannedFile, read_file_text};
use rayon::prelude::*;

use crate::ast::scan_go_ast;
use crate::rules_catalog::build_go_finding;
use crate::strip::{GoStrippedLine, has_go_word, strip_go_file};

/// Scans production `.go` files in one parallel pass returning findings and escape-hatch counts.
#[must_use]
pub fn scan_go_sources(files: &[ScannedFile], config: &RepoConfig) -> PackScan {
    let go_files: Vec<&ScannedFile> = files
        .iter()
        .filter(|f| f.lang == Lang::Go && !f.is_manifest && f.scope == FileScope::Production)
        .collect();

    if go_files.len() >= 8 {
        return go_files
            .par_iter()
            .map(|file| scan_single_go_file(file, config))
            .reduce(PackScan::default, merge_go_scans);
    }

    let mut out = PackScan::default();
    for file in go_files {
        out = merge_go_scans(out, scan_single_go_file(file, config));
    }
    out
}

fn merge_go_scans(mut acc: PackScan, item: PackScan) -> PackScan {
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

fn scan_single_go_file(file: &ScannedFile, config: &RepoConfig) -> PackScan {
    let Some(raw) = read_file_text(file) else {
        return PackScan::default();
    };
    let raw_lines: Vec<&str> = raw.lines().collect();
    let nolints = raw_lines
        .iter()
        .filter(|l| l.contains("//nolint") || l.contains("// nolint"))
        .count();
    let mut capabilities = std::collections::BTreeMap::new();
    if raw.contains("exec.Command")
        || raw.contains("\"os/exec\"")
        || raw.contains("\"net/http\"")
        || raw.contains("net.Dial")
        || raw.contains("http.Client")
        || raw.contains("\"C\"")
    {
        for line in &raw_lines {
            let t = line.trim();
            if t.starts_with("//") {
                continue;
            }
            if t.contains("\"os/exec\"") || t.contains("exec.Command") {
                *capabilities.entry("exec".to_string()).or_insert(0) += 1;
            }
            if t.contains("\"net/http\"") || t.contains("net.Dial") || t.contains("http.Client") {
                *capabilities.entry("network".to_string()).or_insert(0) += 1;
            }
            if t == "import \"C\"" || t.contains("import \"C\"") {
                *capabilities.entry("ffi_cgo".to_string()).or_insert(0) += 1;
            }
        }
    }
    let assumptions = CodeAssumptions {
        allow_attributes: nolints,
        capabilities,
        ..CodeAssumptions::default()
    };
    PackScan {
        findings: scan_go_content(file, raw, &raw_lines, config),
        assumptions,
    }
}

pub(crate) fn scan_go_content(
    file: &ScannedFile,
    raw: &str,
    raw_lines: &[&str],
    config: &RepoConfig,
) -> Vec<Finding> {
    if let Some(ast_findings) = scan_go_ast(file, raw, raw_lines, config) {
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
    let mut ticker_line: Option<(usize, String)> = None;
    let has_max_bytes_reader = full_code.contains("http.MaxBytesReader(");
    let ui_reactive = full_code.contains("NewSignal")
        || full_code.contains("Signal[")
        || full_code.contains("PostUI");
    let mut in_goroutine = false;
    let mut goroutine_depth = 0isize;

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

        if code.contains("exec.Command(") {
            findings.push(build_go_finding(
                "GO_UNBOUNDED_EXEC_COMMAND",
                &file.rel_path,
                line_no,
                raw_line,
            ));
        }

        if code.contains("http.Client{") && !code.contains("Timeout:") {
            findings.push(build_go_finding(
                "GO_HTTP_CLIENT_NO_TIMEOUT",
                &file.rel_path,
                line_no,
                raw_line,
            ));
        }

        if code.contains("io.ReadAll(")
            && code.contains(".Body")
            && !code.contains("LimitReader")
            && !has_max_bytes_reader
        {
            findings.push(build_go_finding(
                "GO_UNBOUNDED_HTTP_READ",
                &file.rel_path,
                line_no,
                raw_line,
            ));
        }

        if code.contains("time.NewTicker(")
            && !trimmed.starts_with("return ")
            && !code.contains(".t =")
            && ticker_line.is_none()
        {
            ticker_line = Some((line_no, raw_line.to_string()));
        }

        if line.in_for_loop && code.contains("time.After(") {
            findings.push(build_go_finding(
                "GO_TIME_AFTER_IN_LOOP",
                &file.rel_path,
                line_no,
                raw_line,
            ));
        }

        if !is_main_pkg
            && (code.contains("os.Exit(")
                || code.contains("log.Fatal(")
                || code.contains("log.Fatalf(")
                || code.contains("log.Fatalln("))
        {
            findings.push(build_go_finding(
                "GO_OS_EXIT_IN_LIB",
                &file.rel_path,
                line_no,
                raw_line,
            ));
        }

        if code.contains("fmt.Errorf(")
            && !raw_line.contains("%w")
            && (raw_line.contains("%v") || raw_line.contains("%s"))
            && (code.contains(", err") || code.contains(".Error()"))
        {
            findings.push(build_go_finding(
                "GO_ERRORF_NO_WRAP",
                &file.rel_path,
                line_no,
                raw_line,
            ));
        }

        if ui_reactive {
            if trimmed.starts_with("go func(") {
                in_goroutine = true;
                goroutine_depth = 0;
            }
            if in_goroutine {
                goroutine_depth += isize::try_from(code.bytes().filter(|&b| b == b'{').count())
                    .unwrap_or(0)
                    - isize::try_from(code.bytes().filter(|&b| b == b'}').count()).unwrap_or(0);
                if (code.contains(".Set(") || code.contains(".Update("))
                    && !(code.contains("PostUI(")
                        || code.contains("postUI(")
                        || code.contains("post_ui("))
                {
                    findings.push(build_go_finding(
                        "GO_BG_UI_MUTATION",
                        &file.rel_path,
                        line_no,
                        raw_line,
                    ));
                }
                if goroutine_depth <= 0 && code.contains('}') {
                    in_goroutine = false;
                }
            }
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

    if let Some((line_no, snip)) = ticker_line
        && !full_code.contains(".Stop()")
    {
        findings.push(build_go_finding(
            "GO_TICKER_NO_STOP",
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
        let hits = scan_go_content(&file, broken, &raw_lines, &RepoConfig::default());
        assert!(hits.iter().any(|f| f.rule_id == "GO_PROD_PANIC"));
    }
}
