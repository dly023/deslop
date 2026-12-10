//! Additional Rust idiom, soundness, and test-hygiene D0 predicates.

use core_ratchet::reason::validate_reason;

use crate::scan_checks::collect_fn_signature;
use crate::strip::{StrippedLine, has_word};

/// Returns true when source sets crate/module-level `#[deny(warnings)]` or `#[forbid(warnings)]`.
#[must_use]
pub(crate) fn has_deny_warnings_attr(code: &str) -> bool {
    let compact: String = code.chars().filter(|c| !c.is_whitespace()).collect();
    if !(compact.contains("#![deny(")
        || compact.contains("#![forbid(")
        || compact.contains("#[deny(")
        || compact.contains("#[forbid("))
    {
        return false;
    }
    has_word(code, "warnings")
}

/// Returns true when a function parameter takes `&String`, `&Vec<T>`, or `&Box<T>` (excluding `&mut`).
#[must_use]
pub(crate) fn has_borrowed_owned_param(lines: &[StrippedLine], start: usize) -> bool {
    let Some(sig) = collect_fn_signature(lines, start) else {
        return false;
    };
    let Some(params) = extract_fn_param_slice(&sig) else {
        return false;
    };
    let mut rest = params;
    while let Some(pos) = rest.find('&') {
        let after_amp = rest[pos + 1..].trim_start();
        let after_lt = skip_optional_lifetime(after_amp);
        if after_lt.starts_with("mut")
            && after_lt
                .as_bytes()
                .get(3)
                .is_some_and(|b| !b.is_ascii_alphanumeric() && *b != b'_')
        {
            rest = after_lt;
            continue;
        }
        if starts_with_ident(after_lt, "String")
            || starts_with_generic_type(after_lt, "Vec")
            || starts_with_generic_type(after_lt, "Box")
        {
            return true;
        }
        rest = after_lt;
    }
    false
}

/// Returns true for non-prelude wildcard imports (`use foo::*;`) in production code.
#[must_use]
pub(crate) fn is_non_prelude_glob_import(code: &str) -> bool {
    let trimmed = code.trim();
    if !trimmed.starts_with("use ") {
        return false;
    }
    if !(trimmed.contains("::*;") || trimmed.contains("::*,") || trimmed.contains("::* ")) {
        return false;
    }
    !(trimmed.contains("self::*") || trimmed.contains("super::*") || trimmed.contains("prelude::*"))
}

/// Returns true when a poisoned lock is silently unwrapped via `.into_inner()`.
#[must_use]
pub(crate) fn has_poison_into_inner(lines: &[StrippedLine], start: usize) -> bool {
    let code = lines[start].code.as_str();
    if code.contains("PoisonError::into_inner") {
        return true;
    }
    if !code.contains(".unwrap_or_else(") {
        return false;
    }
    let mut span = String::new();
    for line in lines.iter().skip(start).take(4) {
        span.push(' ');
        span.push_str(line.code.trim());
        if line.code.contains(';') {
            break;
        }
    }
    span.contains(".into_inner()")
}

/// Returns true when production code invokes `mem::forget(...)`.
#[must_use]
pub(crate) fn has_mem_forget(code: &str) -> bool {
    code.contains("mem::forget(")
}

/// Returns true when `code` performs blocking `std::fs` or `std::thread::sleep` I/O,
/// including via `use std::fs;` / `use std::thread;` imports in the file.
#[must_use]
pub(crate) fn is_blocking_call(code: &str, full_code: &str) -> bool {
    if code.contains("std::fs::") || code.contains("std::thread::sleep(") {
        return true;
    }
    if full_code.contains("use std::fs") && has_unqualified_module_call(code, "fs::") {
        return true;
    }
    full_code.contains("use std::thread") && code.contains("thread::sleep(")
}

fn has_unqualified_module_call(code: &str, prefix: &str) -> bool {
    let bytes = code.as_bytes();
    let mut from = 0usize;
    while let Some(rel) = code[from..].find(prefix) {
        let start = from + rel;
        let preceded_by_ident_or_colon = start > 0
            && (bytes[start - 1].is_ascii_alphanumeric()
                || bytes[start - 1] == b'_'
                || bytes[start - 1] == b':');
        if !preceded_by_ident_or_colon {
            return true;
        }
        from = start + prefix.len();
    }
    false
}

/// Returns true when a test uses bare `#[ignore]` or `#[ignore = "<trivial>"]`.
#[must_use]
pub(crate) fn has_unjustified_ignore_test(raw_line: &str, stripped_code: &str) -> bool {
    let trimmed = stripped_code.trim();
    if !trimmed.starts_with("#[ignore") {
        return false;
    }
    let compact: String = trimmed.chars().filter(|c| !c.is_whitespace()).collect();
    if compact == "#[ignore]" {
        return true;
    }
    if !compact.starts_with("#[ignore=") {
        return false;
    }
    let Some(reason) = extract_quoted_ignore_reason(raw_line) else {
        return true;
    };
    validate_reason(&reason).is_err()
}

fn extract_fn_param_slice(sig: &str) -> Option<&str> {
    let open = sig.find('(')?;
    let mut depth = 0usize;
    for (idx, ch) in sig[open..].char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(&sig[open + 1..open + idx]);
                }
            }
            _ => {}
        }
    }
    None
}

fn skip_optional_lifetime(s: &str) -> &str {
    let Some(rest) = s.strip_prefix('\'') else {
        return s;
    };
    let len = rest
        .find(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .unwrap_or(rest.len());
    rest[len..].trim_start()
}

fn starts_with_ident(s: &str, ident: &str) -> bool {
    let Some(rest) = s.strip_prefix(ident) else {
        return false;
    };
    rest.chars()
        .next()
        .is_none_or(|c| !c.is_ascii_alphanumeric() && c != '_')
}

fn starts_with_generic_type(s: &str, ident: &str) -> bool {
    let Some(rest) = s.strip_prefix(ident) else {
        return false;
    };
    rest.trim_start().starts_with('<')
}

fn extract_quoted_ignore_reason(raw: &str) -> Option<String> {
    let eq_pos = raw.find('=')?;
    let after_eq = raw[eq_pos + 1..].trim_start();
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
