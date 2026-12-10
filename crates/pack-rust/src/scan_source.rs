//! Static D0 scanner for all 24 Rust `.rs` source rules and production escape-hatch metrics.

use std::path::Path;

use core_contract::types::{CodeAssumptions, FileScope, Finding, Lang};
use core_scanner::walker::{ScannedFile, read_file_text};

use crate::scan_checks::{
    check_unsafe_and_lint_attrs, collect_rust_assumptions_impl, has_box_dyn_error_pub_api,
    has_piped_drain, has_raw_bool_param, has_sql_begin_deferred, has_std_mutex_across_await,
    is_library_source, is_silent_error_drop, is_unbounded_channel, make_finding,
    missing_mod_target,
};
use crate::scan_idioms::{
    has_borrowed_owned_param, has_deny_warnings_attr, has_mem_forget, has_poison_into_inner,
    has_unjustified_ignore_test, is_blocking_call, is_non_prelude_glob_import,
};
use crate::strip::{has_macro_call, has_method_call, strip_rust_file};

const CLONE_DENSITY_THRESHOLD: usize = 8;

/// Scans all discovered `.rs` files in `files` across the 31 Rust source rules.
#[must_use]
pub fn scan_rust_sources(root: &Path, files: &[ScannedFile]) -> Vec<Finding> {
    let rust_files: Vec<&ScannedFile> = files
        .iter()
        .filter(|f| f.lang == Lang::Rust && !f.is_manifest)
        .collect();

    if rust_files.len() >= 8 {
        let workers = std::thread::available_parallelism()
            .map(std::num::NonZeroUsize::get)
            .unwrap_or(4)
            .min(rust_files.len());
        let chunk_size = rust_files.len().div_ceil(workers);
        let mut all = Vec::new();
        std::thread::scope(|scope| {
            let handles: Vec<_> = rust_files
                .chunks(chunk_size)
                .map(|chunk| {
                    scope.spawn(move || {
                        let mut local = Vec::new();
                        for file in chunk {
                            local.extend(scan_single_rust_file(root, file));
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
    for file in rust_files {
        out.extend(scan_single_rust_file(root, file));
    }
    out
}

/// Counts production `#[allow]`, `unsafe`, `extern`, and inline assembly metrics.
#[must_use]
pub fn collect_rust_assumptions(files: &[ScannedFile]) -> CodeAssumptions {
    collect_rust_assumptions_impl(files)
}

fn scan_single_rust_file(root: &Path, file: &ScannedFile) -> Vec<Finding> {
    let Some(raw) = read_file_text(file) else {
        return Vec::new();
    };
    let raw_lines: Vec<&str> = raw.lines().collect();
    let stripped = strip_rust_file(raw);
    let mut findings = Vec::new();

    let is_prod = file.scope == FileScope::Production;
    let is_prod_or_build = file.scope.is_production_code();
    let in_lib_crate = is_prod && is_library_source(root, file);
    let full_code: String = stripped
        .iter()
        .filter(|l| !l.in_test)
        .map(|l| l.code.as_str())
        .collect::<Vec<_>>()
        .join("\n");

    let mut clone_count = 0usize;
    let mut piped_line: Option<(usize, String)> = None;
    let mut deflate_line: Option<(usize, String)> = None;

    for (idx, line) in stripped.iter().enumerate() {
        let line_no = idx + 1;
        let code = line.code.as_str();
        let trimmed = code.trim();
        let raw_line = raw_lines.get(idx).copied().unwrap_or("").trim();

        check_unsafe_and_lint_attrs(file, &raw_lines, &stripped, idx, &mut findings);

        if has_unjustified_ignore_test(raw_line, code) {
            findings.push(make_finding(
                "RUST_UNJUSTIFIED_IGNORE_TEST",
                file,
                line_no,
                raw_line,
            ));
        }

        if line.in_test || !is_prod_or_build {
            continue;
        }

        if has_deny_warnings_attr(code) {
            findings.push(make_finding(
                "RUST_DENY_WARNINGS_IN_SRC",
                file,
                line_no,
                raw_line,
            ));
        }

        if has_borrowed_owned_param(&stripped, idx) {
            findings.push(make_finding(
                "RUST_BORROWED_OWNED_PARAM",
                file,
                line_no,
                raw_line,
            ));
        }

        if is_prod && is_non_prelude_glob_import(code) {
            findings.push(make_finding("RUST_GLOB_IMPORT", file, line_no, raw_line));
        }

        if has_poison_into_inner(&stripped, idx) {
            findings.push(make_finding(
                "RUST_POISON_INTO_INNER",
                file,
                line_no,
                raw_line,
            ));
        }

        if is_prod && has_mem_forget(code) {
            findings.push(make_finding("RUST_MEM_FORGET", file, line_no, raw_line));
        }

        if is_prod && (has_method_call(code, "unwrap") || has_method_call(code, "expect")) {
            let rule_id = if line.in_drop_impl {
                "RUST_DROP_PANIC"
            } else {
                "RUST_PROD_UNWRAP"
            };
            findings.push(make_finding(rule_id, file, line_no, raw_line));
        }

        if has_macro_call(code, "dbg") || has_macro_call(code, "todo") {
            findings.push(make_finding("RUST_DBG_OR_TODO", file, line_no, raw_line));
        }

        if is_prod
            && (has_macro_call(code, "panic")
                || has_macro_call(code, "unimplemented")
                || has_macro_call(code, "unreachable"))
        {
            let rule_id = if line.in_drop_impl {
                "RUST_DROP_PANIC"
            } else {
                "RUST_PROD_PANIC"
            };
            findings.push(make_finding(rule_id, file, line_no, raw_line));
        }

        if in_lib_crate && (has_macro_call(code, "println") || has_macro_call(code, "eprintln")) {
            findings.push(make_finding("RUST_PRINTLN_IN_LIB", file, line_no, raw_line));
        }

        if has_raw_bool_param(&stripped, idx) {
            findings.push(make_finding("RUST_RAW_BOOL_PARAM", file, line_no, raw_line));
        }

        if has_box_dyn_error_pub_api(&stripped, idx) {
            findings.push(make_finding(
                "RUST_BOX_DYN_ERROR_API",
                file,
                line_no,
                raw_line,
            ));
        }

        if has_std_mutex_across_await(&stripped, idx, &full_code) {
            findings.push(make_finding(
                "RUST_MUTEX_ACROSS_AWAIT",
                file,
                line_no,
                raw_line,
            ));
        }

        if line.in_async_fn && is_blocking_call(code, &full_code) {
            findings.push(make_finding(
                "RUST_BLOCKING_IN_ASYNC",
                file,
                line_no,
                raw_line,
            ));
        }

        if is_silent_error_drop(&stripped, idx) {
            findings.push(make_finding(
                "RUST_SILENT_ERROR_DROP",
                file,
                line_no,
                raw_line,
            ));
        }

        if code.contains("mem::transmute") {
            findings.push(make_finding("RUST_TRANSMUTE", file, line_no, raw_line));
        }

        if is_unbounded_channel(code) {
            findings.push(make_finding(
                "RUST_UNBOUNDED_CHANNEL",
                file,
                line_no,
                raw_line,
            ));
        }

        if code.contains("Stdio::piped(") && !code.contains(".stdin(") && piped_line.is_none() {
            piped_line = Some((line_no, raw_line.to_string()));
        }

        if code.contains("DeflateDecoder::new") && deflate_line.is_none() {
            deflate_line = Some((line_no, raw_line.to_string()));
        }

        if (has_method_call(code, "transaction")
            && !code.contains(".await")
            && full_code.contains("rusqlite"))
            || has_sql_begin_deferred(raw_line)
        {
            findings.push(make_finding(
                "RUST_SQLITE_DEFERRED_TX",
                file,
                line_no,
                raw_line,
            ));
        }

        if code.contains("Regex::new(")
            && !raw_line.contains("OnceLock")
            && !raw_line.contains("LazyLock")
            && !trimmed.starts_with("static ")
        {
            findings.push(make_finding("RUST_UNCACHED_REGEX", file, line_no, raw_line));
        }

        if trimmed.starts_with("pub use ")
            && trimmed.contains("::*;")
            && !trimmed.contains("self::*")
            && !trimmed.contains("super::*")
        {
            findings.push(make_finding(
                "RUST_WILDCARD_REEXPORT",
                file,
                line_no,
                raw_line,
            ));
        }

        if is_prod && let Some(mod_name) = missing_mod_target(&stripped, idx, file) {
            let mut f = make_finding("RUST_MISSING_MOD_FILE", file, line_no, raw_line);
            f.what = format!(
                "Out-of-line `mod {mod_name};` in '{}' has no matching '{mod_name}.rs' or '{mod_name}/mod.rs'.",
                file.rel_path
            );
            findings.push(f);
        }

        if is_prod {
            clone_count += code.matches(".clone()").count();
        }
    }

    if let Some((line_no, snip)) = piped_line
        && full_code.contains(".spawn(")
        && !has_piped_drain(&full_code)
    {
        findings.push(make_finding(
            "RUST_UNREAD_PIPED_STDIO",
            file,
            line_no,
            &snip,
        ));
    }

    if let Some((line_no, snip)) = deflate_line
        && full_code.contains(".read_to_end(")
        && !full_code.contains(".take(")
    {
        findings.push(make_finding("RUST_UNBOUNDED_DEFLATE", file, line_no, &snip));
    }

    if is_prod && clone_count >= CLONE_DENSITY_THRESHOLD {
        let mut f = make_finding(
            "RUST_CLONE_DENSITY",
            file,
            1,
            &format!("{clone_count} .clone() calls"),
        );
        f.what = format!(
            "File '{}' has {clone_count} `.clone()` calls (threshold: {CLONE_DENSITY_THRESHOLD}).",
            file.rel_path
        );
        findings.push(f);
    }

    findings
}
