//! Intra-crate AST alpha-renaming duplicate private helper detector (`RUST_DUPLICATE_HELPER`).

use std::collections::{BTreeMap, BTreeSet};

use core_contract::types::{FileScope, Finding, Lang};
use core_scanner::fingerprint::compute_alpha_fingerprint;
use core_scanner::walker::{ScannedFile, read_file_text};
use proc_macro2::LineColumn;
use syn::visit::{self, Visit};
use syn::{ExprField, ExprMethodCall, ExprPath, FieldValue, Item, ItemFn, PatIdent, Visibility};

use crate::ast::regions::has_test_attr;
use crate::rules_catalog::make_finding;

const MIN_HELPER_STMTS: usize = 4;
const MIN_HELPER_TOKENS: usize = 18;

struct IndexedRustHelper<'a> {
    file: &'a ScannedFile,
    name: String,
    line: usize,
    normalized: String,
}

/// Scans production Rust files for non-trivial private free functions inside the same crate
/// whose signatures and bodies match after alpha-renaming local bindings and parameters.
#[must_use]
pub(crate) fn scan_duplicate_rust_helpers(
    target_files: &[ScannedFile],
    all_files: &[ScannedFile],
) -> Vec<Finding> {
    let target_paths: BTreeSet<&str> = target_files.iter().map(|f| f.rel_path.as_str()).collect();
    let crate_roots = collect_crate_roots(all_files);

    let mut by_crate: BTreeMap<String, Vec<&ScannedFile>> = BTreeMap::new();
    for file in all_files {
        if file.lang == Lang::Rust && !file.is_manifest && file.scope == FileScope::Production {
            let group = crate_root_for(&file.rel_path, &crate_roots);
            by_crate.entry(group).or_default().push(file);
        }
    }

    let mut findings = Vec::new();
    for files in by_crate.values() {
        let mut seen: BTreeMap<String, Vec<IndexedRustHelper<'_>>> = BTreeMap::new();
        for file in files {
            let Some(raw) = read_file_text(file) else {
                continue;
            };
            let Ok(parsed) = syn::parse_file(raw) else {
                continue;
            };
            let table = LineByteTable::new(raw);
            let raw_lines: Vec<&str> = raw.lines().collect();
            let mut helpers = Vec::new();
            collect_private_fns(&parsed.items, raw, &table, &mut helpers);
            for helper in helpers {
                let Some(entry) = seen
                    .entry(helper.hash.clone())
                    .or_default()
                    .iter()
                    .find(|orig| orig.normalized == helper.normalized)
                else {
                    seen.entry(helper.hash)
                        .or_default()
                        .push(IndexedRustHelper {
                            file,
                            name: helper.name,
                            line: helper.line,
                            normalized: helper.normalized,
                        });
                    continue;
                };

                if target_paths.contains(file.rel_path.as_str()) {
                    let snippet = raw_lines
                        .get(helper.line.saturating_sub(1))
                        .copied()
                        .unwrap_or("")
                        .trim();
                    let mut f = make_finding("RUST_DUPLICATE_HELPER", file, helper.line, snippet);
                    f.what = format!(
                        "Private helper '{}' duplicates '{}' ({}:{}) after renaming local variables and parameters.",
                        helper.name, entry.name, entry.file.rel_path, entry.line
                    );
                    findings.push(f);
                }
            }
        }
    }

    findings
}

struct RawRustHelper {
    name: String,
    line: usize,
    hash: String,
    normalized: String,
}

fn collect_private_fns(
    items: &[Item],
    raw: &str,
    table: &LineByteTable,
    out: &mut Vec<RawRustHelper>,
) {
    for item in items {
        match item {
            Item::Fn(item_fn) if is_eligible_private_helper(item_fn) => {
                if let Some(h) = fingerprint_rust_fn(item_fn, raw, table) {
                    out.push(h);
                }
            }
            Item::Mod(item_mod) if !has_test_attr(&item_mod.attrs) => {
                if let Some((_, ref inner_items)) = item_mod.content {
                    collect_private_fns(inner_items, raw, table, out);
                }
            }
            _ => {}
        }
    }
}

fn is_eligible_private_helper(item_fn: &ItemFn) -> bool {
    !matches!(item_fn.vis, Visibility::Public(_))
        && !has_test_attr(&item_fn.attrs)
        && count_block_stmts(&item_fn.block) >= MIN_HELPER_STMTS
}

fn count_block_stmts(block: &syn::Block) -> usize {
    let mut counter = StmtCounter { count: 0 };
    counter.visit_block(block);
    counter.count
}

struct StmtCounter {
    count: usize,
}

impl<'ast> Visit<'ast> for StmtCounter {
    fn visit_stmt(&mut self, node: &'ast syn::Stmt) {
        self.count += 1;
        visit::visit_stmt(self, node);
    }

    fn visit_item(&mut self, _node: &'ast syn::Item) {
        // Nested items (e.g. local fn/struct declarations) do not inflate the helper's body.
    }
}

fn fingerprint_rust_fn(
    item_fn: &ItemFn,
    raw: &str,
    table: &LineByteTable,
) -> Option<RawRustHelper> {
    let base = table.offset(item_fn.sig.paren_token.span.open().start())?;
    let end = table.offset(item_fn.block.brace_token.span.close().end())?;
    if base >= end {
        return None;
    }
    let slice = raw.get(base..end)?;
    let comments = scan_rust_comments(slice);

    let mut collector = BinderCollector {
        base,
        end,
        table,
        binders: BTreeSet::new(),
        ident_ranges: Vec::new(),
    };
    collector.binders.insert(item_fn.sig.ident.to_string());
    collector.visit_item_fn(item_fn);

    let fp = compute_alpha_fingerprint(
        slice,
        &comments,
        &collector.ident_ranges,
        &collector.binders,
    )?;
    if fp.token_count() < MIN_HELPER_TOKENS {
        return None;
    }
    Some(RawRustHelper {
        name: item_fn.sig.ident.to_string(),
        line: item_fn.sig.ident.span().start().line,
        hash: fp.hash().to_string(),
        normalized: fp.normalized().to_string(),
    })
}

struct BinderCollector<'a> {
    base: usize,
    end: usize,
    table: &'a LineByteTable,
    binders: BTreeSet<String>,
    ident_ranges: Vec<(usize, usize)>,
}

impl BinderCollector<'_> {
    fn record_span(&mut self, start_lc: LineColumn, end_lc: LineColumn) {
        let Some(s) = self.table.offset(start_lc) else {
            return;
        };
        let Some(e) = self.table.offset(end_lc) else {
            return;
        };
        if s >= self.base && e <= self.end && s < e {
            self.ident_ranges.push((s - self.base, e - self.base));
        }
    }
}

impl<'ast> Visit<'ast> for BinderCollector<'_> {
    fn visit_pat_ident(&mut self, node: &'ast PatIdent) {
        let name = node.ident.to_string();
        // Keep UpperCamelCase unit variants/constants (e.g. `None`) anchored.
        if !name.starts_with(|c: char| c.is_ascii_uppercase()) {
            self.binders.insert(name);
            let span = node.ident.span();
            self.record_span(span.start(), span.end());
        }
        visit::visit_pat_ident(self, node);
    }

    fn visit_expr_path(&mut self, node: &'ast ExprPath) {
        if node.qself.is_none()
            && node.path.leading_colon.is_none()
            && node.path.segments.len() == 1
            && let Some(seg) = node.path.segments.first()
            && matches!(seg.arguments, syn::PathArguments::None)
        {
            let span = seg.ident.span();
            self.record_span(span.start(), span.end());
        }
        visit::visit_expr_path(self, node);
    }

    fn visit_expr_field(&mut self, node: &'ast ExprField) {
        // Keep field member names anchored; only descend into the receiver expression.
        self.visit_expr(&node.base);
    }

    fn visit_expr_method_call(&mut self, node: &'ast ExprMethodCall) {
        // Keep method names anchored; descend into receiver and arguments.
        self.visit_expr(&node.receiver);
        for arg in &node.args {
            self.visit_expr(arg);
        }
    }

    fn visit_field_value(&mut self, node: &'ast FieldValue) {
        // Shorthand `Foo { a }` names struct field `a`, so keep it anchored.
        if node.colon_token.is_some() {
            self.visit_expr(&node.expr);
        }
    }

    fn visit_type(&mut self, _node: &'ast syn::Type) {
        // Type identifiers must stay anchored so `Vec<u32>` and `Vec<u64>` never collide.
    }
}

struct LineByteTable {
    line_starts: Vec<usize>,
    lines: Vec<String>,
}

impl LineByteTable {
    fn new(raw: &str) -> Self {
        let mut line_starts = Vec::new();
        let mut lines = Vec::new();
        let mut pos = 0usize;
        for chunk in raw.split_inclusive('\n') {
            line_starts.push(pos);
            lines.push(chunk.to_string());
            pos = pos.saturating_add(chunk.len());
        }
        if pos == raw.len() && line_starts.is_empty() {
            line_starts.push(0);
            lines.push(String::new());
        }
        Self { line_starts, lines }
    }

    fn offset(&self, lc: LineColumn) -> Option<usize> {
        let idx = lc.line.checked_sub(1)?;
        let line_start = *self.line_starts.get(idx)?;
        let line_text = self.lines.get(idx)?;
        let mut col_bytes = 0usize;
        for (seen, ch) in line_text.chars().enumerate() {
            if seen == lc.column {
                break;
            }
            col_bytes = col_bytes.saturating_add(ch.len_utf8());
        }
        Some(line_start.saturating_add(col_bytes))
    }
}

fn scan_rust_comments(src: &str) -> Vec<(usize, usize)> {
    let bytes = src.as_bytes();
    let mut ranges = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        let next = bytes.get(i + 1).copied();
        if b == b'"' {
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' {
                    i += 2;
                    continue;
                }
                if bytes[i] == b'"' {
                    i += 1;
                    break;
                }
                i += 1;
            }
            continue;
        }
        if b == b'/' && next == Some(b'/') {
            let start = i;
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            ranges.push((start, i));
            continue;
        }
        if b == b'/' && next == Some(b'*') {
            let start = i;
            let mut depth = 1usize;
            i += 2;
            while i < bytes.len() && depth > 0 {
                let c = bytes[i];
                let n = bytes.get(i + 1).copied();
                if c == b'/' && n == Some(b'*') {
                    depth += 1;
                    i += 2;
                } else if c == b'*' && n == Some(b'/') {
                    depth -= 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
            ranges.push((start, i.min(bytes.len())));
            continue;
        }
        i += 1;
    }
    ranges
}

fn collect_crate_roots(all_files: &[ScannedFile]) -> Vec<String> {
    let mut roots: Vec<String> = all_files
        .iter()
        .filter(|f| f.is_manifest && f.lang == Lang::Rust && f.rel_path.ends_with("Cargo.toml"))
        .map(|f| {
            f.rel_path
                .rsplit_once('/')
                .map_or("", |(dir, _)| dir)
                .to_string()
        })
        .collect();
    roots.sort_by_key(|r| std::cmp::Reverse(r.len()));
    roots
}

fn crate_root_for(rel_path: &str, crate_roots: &[String]) -> String {
    for root in crate_roots {
        if root.is_empty() {
            return String::new();
        }
        if rel_path.starts_with(root.as_str()) && rel_path.as_bytes().get(root.len()) == Some(&b'/')
        {
            return root.clone();
        }
    }
    if rel_path.starts_with("crates/")
        && let Some(rest) = rel_path.strip_prefix("crates/")
        && let Some((name, _)) = rest.split_once('/')
    {
        return format!("crates/{name}");
    }
    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;
    use core_scanner::walker::new_scanned_file;
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    static DUP_RS_SEQ: AtomicU64 = AtomicU64::new(0);

    #[test]
    fn flags_renamed_private_rust_helpers_and_ignores_distinct_field_accesses() {
        let id = DUP_RS_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("deslop-rs-dup-{}-{id}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("src")).unwrap();
        let a_src = r#"
fn alpha(items: &[String]) -> usize {
    let mut total = 0usize;
    for item in items {
        let trimmed = item.trim();
        if !trimmed.is_empty() {
            total += trimmed.len();
        }
    }
    total
}
"#;
        let b_src = r#"
fn beta(entries: &[String]) -> usize {
    let mut acc = 0usize;
    for entry in entries {
        let clean = entry.trim();
        if !clean.is_empty() {
            acc += clean.len();
        }
    }
    acc
}
fn field_a(entry: &Entry) -> usize {
    let first = entry.alpha;
    let total = first + entry.alpha;
    if total > 0 { total } else { 0 }
}
fn field_b(item: &Entry) -> usize {
    let first = item.beta;
    let total = first + item.beta;
    if total > 0 { total } else { 0 }
}
fn shorthand_a(alpha: usize) -> Pair {
    let v = alpha + 1;
    let w = v + alpha;
    if w > 0 { Pair { alpha } } else { Pair { alpha } }
}
fn shorthand_b(beta: usize) -> Pair {
    let v = beta + 1;
    let w = v + beta;
    if w > 0 { Pair { beta } } else { Pair { beta } }
}
"#;
        fs::write(dir.join("src/a.rs"), a_src).unwrap();
        fs::write(dir.join("src/b.rs"), b_src).unwrap();

        let files = vec![
            new_scanned_file(
                "src/a.rs".into(),
                dir.join("src/a.rs"),
                Lang::Rust,
                FileScope::Production,
            ),
            new_scanned_file(
                "src/b.rs".into(),
                dir.join("src/b.rs"),
                Lang::Rust,
                FileScope::Production,
            ),
        ];
        let hits = scan_duplicate_rust_helpers(&files, &files);
        let _ = fs::remove_dir_all(&dir);

        assert_eq!(hits.len(), 1, "hits: {hits:?}");
        assert_eq!(hits[0].rule_id, "RUST_DUPLICATE_HELPER");
        assert_eq!(hits[0].file, "src/b.rs");
        assert!(hits[0].what.contains("alpha"));
    }
}
