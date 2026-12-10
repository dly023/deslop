//! Helper predicates and assumption counters shared by `scan_source`.

use std::path::Path;

use core_contract::types::{CodeAssumptions, FileScope, Finding, Lang, Layer, Severity};
use core_ratchet::reason::validate_reason;
use core_scanner::rules::extract_reason_attr;
use core_scanner::walker::{ScannedFile, read_file_text};

use crate::rules_catalog::RUST_RULES;
use crate::strip::{StrippedLine, has_macro_call, has_method_call, has_word, strip_rust_file};

pub(crate) const BROAD_ALLOW_GROUPS: &[&str] = &[
    "warnings",
    "unused",
    "rust_2018_idioms",
    "rust_2018_compatibility",
    "rust_2021_compatibility",
    "rust_2024_compatibility",
    "future_incompatible",
    "nonstandard_style",
    "let_underscore",
    "clippy::all",
    "clippy::pedantic",
    "clippy::nursery",
    "clippy::cargo",
    "clippy::restriction",
    "clippy::complexity",
    "clippy::style",
    "clippy::perf",
    "clippy::correctness",
    "clippy::suspicious",
    "rustdoc::all",
];

const FALLIBLE_DROP_METHODS: &[&str] = &[
    "send",
    "write",
    "write_all",
    "flush",
    "remove_file",
    "remove_dir_all",
    "create_dir_all",
    "rename",
    "copy",
    "set_permissions",
];

/// Counts production `#[allow]`, `unsafe`, `extern`, and inline assembly metrics.
#[must_use]
pub(crate) fn collect_rust_assumptions_impl(files: &[ScannedFile]) -> CodeAssumptions {
    let mut assumptions = CodeAssumptions::default();
    for file in files {
        if file.lang != Lang::Rust || file.is_manifest || file.scope != FileScope::Production {
            continue;
        }
        let Some(raw) = read_file_text(file) else {
            continue;
        };
        for line in strip_rust_file(raw) {
            if line.in_test {
                continue;
            }
            let trimmed = line.code.trim();
            if trimmed.starts_with("#[allow(") || trimmed.starts_with("#![allow(") {
                assumptions.allow_attributes += 1;
            }
            if has_unsafe_token(trimmed) {
                assumptions.unsafe_blocks += 1;
            }
            if has_word(trimmed, "extern") && trimmed.contains('"') {
                assumptions.ffi_externs += 1;
            }
            if has_macro_call(trimmed, "asm")
                || has_macro_call(trimmed, "naked_asm")
                || has_macro_call(trimmed, "global_asm")
            {
                assumptions.inline_asm += 1;
            }
        }
    }
    assumptions
}

pub(crate) fn check_unsafe_and_lint_attrs(
    file: &ScannedFile,
    raw_lines: &[&str],
    stripped: &[StrippedLine],
    idx: usize,
    findings: &mut Vec<Finding>,
) {
    let line_no = idx + 1;
    let code = stripped[idx].code.trim();
    let raw = raw_lines.get(idx).copied().unwrap_or("").trim();

    if has_unsafe_token(code) {
        let mut safety_text = None;
        let mut cur = idx;
        if let Some(pos) = raw.find("SAFETY:") {
            safety_text = Some(raw[pos + "SAFETY:".len()..].trim().to_string());
        } else {
            while cur > 0 {
                cur -= 1;
                let prev = raw_lines[cur].trim();
                if prev.is_empty() || prev.starts_with("#[") {
                    continue;
                }
                if let Some(pos) = prev.find("SAFETY:") {
                    safety_text = Some(prev[pos + "SAFETY:".len()..].trim().to_string());
                    break;
                }
                if prev.starts_with("//") {
                    continue;
                }
                break;
            }
        }
        match safety_text {
            None => findings.push(make_finding("RUST_UNDOCUMENTED_UNSAFE", file, line_no, raw)),
            Some(ref text) if validate_reason(text).is_err() => {
                findings.push(make_finding("RUST_WEAK_SAFETY_COMMENT", file, line_no, raw));
            }
            Some(_) => {}
        }
    }

    let is_allow = code.starts_with("#[allow(") || code.starts_with("#![allow(");
    let is_expect = code.starts_with("#[expect(") || code.starts_with("#![expect(");
    if !is_allow && !is_expect {
        return;
    }

    let (stripped_span, end_idx) = collect_until_balanced(stripped, idx, 32);
    let is_broad = is_allow && BROAD_ALLOW_GROUPS.iter().any(|g| stripped_span.contains(g));
    if is_broad {
        findings.push(make_finding("RUST_BROAD_ALLOW", file, line_no, raw));
    }

    let raw_span: String = raw_lines[idx..=end_idx].join(" ");
    match extract_reason_attr(&raw_span) {
        None if is_allow => findings.push(make_finding(
            "RUST_ALLOW_WITHOUT_REASON",
            file,
            line_no,
            raw,
        )),
        Some(reason) if validate_reason(&reason).is_err() => {
            findings.push(make_finding("RUST_TRIVIAL_LINT_REASON", file, line_no, raw));
        }
        Some(_) if is_allow && !is_broad => {
            findings.push(make_finding("RUST_ALLOW_OVER_EXPECT", file, line_no, raw));
        }
        _ => {}
    }
}

pub(crate) fn has_unsafe_token(code: &str) -> bool {
    if !has_word(code, "unsafe") || code.starts_with("#[") || code.contains("r#unsafe") {
        return false;
    }
    let after = code.split("unsafe").nth(1).unwrap_or("").trim_start();
    after.starts_with('{')
        || after.starts_with("fn ")
        || after.starts_with("impl")
        || after.starts_with("trait ")
        || after.starts_with("extern")
}

fn collect_until_balanced(
    lines: &[StrippedLine],
    start: usize,
    max_lines: usize,
) -> (String, usize) {
    let mut joined = String::new();
    let mut depth = 0isize;
    let mut end_idx = start;
    for (offset, l) in lines.iter().enumerate().skip(start).take(max_lines) {
        end_idx = offset;
        joined.push(' ');
        joined.push_str(l.code.trim());
        depth += isize::try_from(l.code.matches('(').count()).unwrap_or(0);
        depth -= isize::try_from(l.code.matches(')').count()).unwrap_or(0);
        if depth <= 0 && l.code.contains(')') {
            break;
        }
    }
    (joined, end_idx)
}

pub(crate) fn collect_fn_signature(lines: &[StrippedLine], start: usize) -> Option<String> {
    let first = lines[start].code.trim();
    if !has_word(first, "fn") {
        return None;
    }
    let mut joined = String::new();
    for l in lines.iter().skip(start).take(10) {
        joined.push(' ');
        joined.push_str(l.code.trim());
        if l.code.contains('{') || l.code.contains(';') {
            break;
        }
    }
    Some(joined)
}

pub(crate) fn has_raw_bool_param(lines: &[StrippedLine], start: usize) -> bool {
    let Some(sig) = collect_fn_signature(lines, start) else {
        return false;
    };
    let Some(open) = sig.find('(') else {
        return false;
    };
    let mut depth = 0usize;
    let mut close = sig.len();
    for (idx, ch) in sig[open..].char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    close = open + idx;
                    break;
                }
            }
            _ => {}
        }
    }
    let params = &sig[open..close];
    params.contains(": bool") && has_word(params, "bool")
}

pub(crate) fn has_box_dyn_error_pub_api(lines: &[StrippedLine], start: usize) -> bool {
    let Some(sig) = collect_fn_signature(lines, start) else {
        return false;
    };
    has_word(&sig, "pub")
        && sig.contains("Box<")
        && has_word(&sig, "dyn")
        && (has_word(&sig, "Error") || sig.contains("std::error::Error"))
}

pub(crate) fn has_std_mutex_across_await(
    lines: &[StrippedLine],
    start: usize,
    full_code: &str,
) -> bool {
    let cur = &lines[start];
    if !cur.in_async_fn {
        return false;
    }
    let code = cur.code.as_str();
    let Some(lock_pos) = [".lock(", ".read(", ".write("]
        .iter()
        .filter_map(|pat| code.find(pat).map(|p| p + pat.len()))
        .min()
    else {
        return false;
    };
    if code.contains(".lock().await")
        || code.contains(".read().await")
        || code.contains(".write().await")
    {
        return false;
    }
    let file_uses_std_sync = code.contains("std::sync::Mutex")
        || code.contains("std::sync::RwLock")
        || full_code.contains("std::sync::Mutex")
        || full_code.contains("std::sync::RwLock")
        || full_code.contains("use std::sync::{");
    if !file_uses_std_sync {
        return false;
    }
    let mut scope_depth = 0isize;
    let first_tail = &code[lock_pos..];
    let rest_tails = lines
        .iter()
        .skip(start + 1)
        .take(60)
        .take_while(|l| l.in_async_fn)
        .map(|l| l.code.as_str());
    for segment in std::iter::once(first_tail).chain(rest_tails) {
        for (byte_i, ch) in segment.char_indices() {
            if segment[byte_i..].starts_with("drop(") {
                return false;
            }
            if segment[byte_i..].starts_with(".await") {
                return true;
            }
            if ch == '{' {
                scope_depth += 1;
            } else if ch == '}' {
                scope_depth -= 1;
                if scope_depth < 0 {
                    return false;
                }
            }
        }
    }
    false
}

pub(crate) fn is_silent_error_drop(lines: &[StrippedLine], start: usize) -> bool {
    let line_code = lines[start].code.as_str();
    let Some(pos) = line_code.find("let _ =") else {
        return false;
    };
    let mut stmt = String::from(&line_code[pos..]);
    if !stmt.contains(';') {
        for l in lines.iter().skip(start + 1).take(4) {
            stmt.push(' ');
            stmt.push_str(l.code.trim());
            if l.code.contains(';') {
                break;
            }
        }
    }
    FALLIBLE_DROP_METHODS
        .iter()
        .any(|m| has_method_call(&stmt, m))
        || stmt.contains(".await")
}

pub(crate) fn is_unbounded_channel(code: &str) -> bool {
    if has_word(code, "unbounded_channel")
        && (code.contains("unbounded_channel(") || code.contains("unbounded_channel::"))
    {
        return true;
    }
    if code.contains("::unbounded(") {
        return true;
    }
    if let Some(pos) = code.find("mpsc::channel") {
        let rest = code[pos + "mpsc::channel".len()..].trim_start();
        let after_gen = if let Some(after) = rest.strip_prefix("::<") {
            after
                .split_once('>')
                .map_or("", |(_, tail)| tail.trim_start())
        } else {
            rest
        };
        return after_gen.starts_with("()");
    }
    false
}

pub(crate) fn has_sql_begin_deferred(raw_line: &str) -> bool {
    let mut in_quote = false;
    let mut escaped = false;
    let mut lit = String::new();
    for ch in raw_line.chars() {
        if in_quote {
            if escaped {
                lit.push(ch);
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                if literal_has_begin_deferred(&lit) {
                    return true;
                }
                lit.clear();
                in_quote = false;
            } else {
                lit.push(ch);
            }
        } else if ch == '"' {
            in_quote = true;
        }
    }
    false
}

fn literal_has_begin_deferred(lit: &str) -> bool {
    let upper = lit.to_ascii_uppercase();
    let mut words = upper.split_whitespace();
    while let Some(w) = words.next() {
        if w == "BEGIN" && words.next() == Some("DEFERRED") {
            return true;
        }
    }
    false
}

pub(crate) fn has_piped_drain(full_code: &str) -> bool {
    full_code.contains(".wait_with_output(")
        || full_code.contains(".stdout.take()")
        || full_code.contains(".stderr.take()")
        || full_code.contains("stdout.as_mut()")
        || full_code.contains("stderr.as_mut()")
}

pub(crate) fn missing_mod_target(
    lines: &[StrippedLine],
    idx: usize,
    file: &ScannedFile,
) -> Option<String> {
    let trimmed = lines[idx].code.trim();
    if idx > 0 && lines[idx - 1].code.contains("#[path") {
        return None;
    }
    let after_vis = trimmed
        .strip_prefix("pub(crate) ")
        .or_else(|| trimmed.strip_prefix("pub(super) "))
        .or_else(|| trimmed.strip_prefix("pub "))
        .unwrap_or(trimmed);
    let after_mod = after_vis.strip_prefix("mod ")?.trim();
    let name = after_mod.strip_suffix(';')?.trim();
    if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
        return None;
    }
    let parent = file.abs_path.parent()?;
    let file_stem = file.abs_path.file_stem()?.to_str()?;
    let search_base = if matches!(file_stem, "lib" | "main" | "mod") {
        parent.to_path_buf()
    } else {
        parent.join(file_stem)
    };
    let rs_candidate = search_base.join(format!("{name}.rs"));
    let mod_candidate = search_base.join(name).join("mod.rs");
    if rs_candidate.is_file() || mod_candidate.is_file() {
        None
    } else {
        Some(name.to_string())
    }
}

pub(crate) fn is_library_source(root: &Path, file: &ScannedFile) -> bool {
    if file.rel_path.ends_with("/src/main.rs")
        || file.rel_path == "src/main.rs"
        || file.rel_path.contains("/src/bin/")
        || file.rel_path.starts_with("src/bin/")
    {
        return false;
    }
    let mut cur = file.abs_path.parent();
    while let Some(dir) = cur {
        if dir.join("Cargo.toml").is_file() {
            return dir.join("src/lib.rs").is_file();
        }
        if dir == root {
            break;
        }
        cur = dir.parent();
    }
    false
}

pub(crate) fn make_finding(
    rule_id: &str,
    file: &ScannedFile,
    line: usize,
    snippet: &str,
) -> Finding {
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
            format!("Rust static finding '{rule_id}'."),
            "Static verification flagged this pattern.".to_string(),
            "Refactor the flagged expression cleanly.".to_string(),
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
