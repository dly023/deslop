//! Intra-package AST alpha-renaming duplicate private helper detector (`GO_DUPLICATE_HELPER`).

use std::collections::{BTreeMap, BTreeSet};

use core_contract::types::{FileScope, Finding, Lang};
use core_scanner::fingerprint::compute_alpha_fingerprint;
use core_scanner::walker::{ScannedFile, read_file_text};
use tree_sitter::Node;

use crate::ast::helpers::parse_go_tree;
use crate::rules_catalog::build_go_finding;

const MIN_HELPER_STMTS: usize = 4;
const MIN_HELPER_TOKENS: usize = 18;

struct IndexedGoHelper<'a> {
    file: &'a ScannedFile,
    name: String,
    line: usize,
    normalized: String,
}

/// Scans production Go files for non-trivial unexported package functions that match
/// after alpha-renaming local variables and parameters while anchoring field/type names.
#[must_use]
pub(crate) fn scan_duplicate_go_helpers(
    target_files: &[ScannedFile],
    all_files: &[ScannedFile],
) -> Vec<Finding> {
    let target_paths: BTreeSet<&str> = target_files.iter().map(|f| f.rel_path.as_str()).collect();
    let mut by_pkg: BTreeMap<&str, Vec<&ScannedFile>> = BTreeMap::new();
    for file in all_files {
        if file.lang == Lang::Go && !file.is_manifest && file.scope == FileScope::Production {
            let pkg_dir = file.rel_path.rsplit_once('/').map_or("", |(d, _)| d);
            by_pkg.entry(pkg_dir).or_default().push(file);
        }
    }

    let mut findings = Vec::new();
    for files in by_pkg.values() {
        let mut seen: BTreeMap<String, Vec<IndexedGoHelper<'_>>> = BTreeMap::new();
        for file in files {
            let Some(raw) = read_file_text(file) else {
                continue;
            };
            let Some(tree) = parse_go_tree(raw) else {
                continue;
            };
            let root = tree.root_node();
            if root.has_error() {
                continue;
            }
            let bytes = raw.as_bytes();
            let raw_lines: Vec<&str> = raw.lines().collect();

            let mut cursor = root.walk();
            for child in root.named_children(&mut cursor) {
                if child.kind() != "function_declaration" {
                    continue;
                }
                let Some(helper) = fingerprint_go_fn(child, raw, bytes) else {
                    continue;
                };
                if let Some(orig) = seen
                    .get(&helper.hash)
                    .and_then(|list| list.iter().find(|o| o.normalized == helper.normalized))
                {
                    if target_paths.contains(file.rel_path.as_str()) {
                        let snip = raw_lines
                            .get(helper.line.saturating_sub(1))
                            .copied()
                            .unwrap_or("")
                            .trim();
                        let mut f = build_go_finding(
                            "GO_DUPLICATE_HELPER",
                            &file.rel_path,
                            helper.line,
                            snip,
                        );
                        f.what = format!(
                            "Unexported helper '{}' duplicates '{}' ({}:{}) after renaming local variables and parameters.",
                            helper.name, orig.name, orig.file.rel_path, orig.line
                        );
                        findings.push(f);
                    }
                } else {
                    seen.entry(helper.hash).or_default().push(IndexedGoHelper {
                        file,
                        name: helper.name,
                        line: helper.line,
                        normalized: helper.normalized,
                    });
                }
            }
        }
    }

    findings
}

struct RawGoHelper {
    name: String,
    line: usize,
    hash: String,
    normalized: String,
}

fn fingerprint_go_fn(func: Node<'_>, raw: &str, bytes: &[u8]) -> Option<RawGoHelper> {
    let name_node = func.child_by_field_name("name")?;
    let name = name_node.utf8_text(bytes).ok()?;
    let first = name.chars().next()?;
    if !first.is_ascii_lowercase() || matches!(name, "main" | "init") {
        return None;
    }
    let params = func.child_by_field_name("parameters")?;
    let body = func.child_by_field_name("body")?;
    if count_body_statements(body) < MIN_HELPER_STMTS {
        return None;
    }
    let base = params.start_byte();
    let end = body.end_byte();
    let slice = raw.get(base..end)?;

    let mut comments = Vec::new();
    let mut idents = Vec::new();
    let mut binders = BTreeSet::new();
    binders.insert(name.to_string());
    collect_go_nodes(
        func,
        bytes,
        base,
        end,
        &mut comments,
        &mut idents,
        &mut binders,
    );

    let fp = compute_alpha_fingerprint(slice, &comments, &idents, &binders)?;
    if fp.token_count() < MIN_HELPER_TOKENS {
        return None;
    }
    Some(RawGoHelper {
        name: name.to_string(),
        line: name_node.start_position().row + 1,
        hash: fp.hash().to_string(),
        normalized: fp.normalized().to_string(),
    })
}

fn count_body_statements(node: Node<'_>) -> usize {
    if node.kind() == "func_literal" {
        return 0;
    }
    let mut count = 0usize;
    let kind = node.kind();
    let is_block = kind == "statement_list";
    let is_case = matches!(
        kind,
        "expression_case" | "default_case" | "type_case" | "communication_case"
    );
    let value_id = if is_case {
        node.child_by_field_name("value").map(|v| v.id())
    } else {
        None
    };
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        if child.kind() == "comment" {
            continue;
        }
        if is_block || (is_case && value_id != Some(child.id())) {
            count += 1;
        }
        count += count_body_statements(child);
    }
    count
}

fn collect_go_nodes(
    node: Node<'_>,
    bytes: &[u8],
    base: usize,
    end: usize,
    comments: &mut Vec<(usize, usize)>,
    idents: &mut Vec<(usize, usize)>,
    binders: &mut BTreeSet<String>,
) {
    let kind = node.kind();
    let s = node.start_byte();
    let e = node.end_byte();
    if kind == "comment" && s >= base && e <= end && s < e {
        comments.push((s - base, e - base));
        return;
    }
    // `field_identifier` and `type_identifier` are distinct kinds in tree-sitter-go,
    // so only bare `identifier` joins the renameable set.
    if kind == "identifier" && s >= base && e <= end && s < e {
        idents.push((s - base, e - base));
    }
    match kind {
        "parameter_declaration" | "variadic_parameter_declaration" | "var_spec" | "const_spec" => {
            let mut c = node.walk();
            for ch in node.children_by_field_name("name", &mut c) {
                if ch.kind() == "identifier"
                    && let Ok(txt) = ch.utf8_text(bytes)
                {
                    binders.insert(txt.to_string());
                }
            }
        }
        "short_var_declaration" | "range_clause" => {
            if let Some(left) = node.child_by_field_name("left") {
                let mut c = left.walk();
                for ch in left.named_children(&mut c) {
                    if ch.kind() == "identifier"
                        && let Ok(txt) = ch.utf8_text(bytes)
                    {
                        binders.insert(txt.to_string());
                    }
                }
            }
        }
        _ => {}
    }
    if kind == "keyed_element" && node.named_child_count() >= 2 {
        // Keep struct/map literal keys anchored; only descend into the value child.
        if let Some(val) = node.named_child(1) {
            collect_go_nodes(val, bytes, base, end, comments, idents, binders);
        }
        return;
    }
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        collect_go_nodes(child, bytes, base, end, comments, idents, binders);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core_scanner::walker::new_scanned_file;
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    static DUP_GO_SEQ: AtomicU64 = AtomicU64::new(0);

    #[test]
    fn flags_renamed_unexported_go_helpers_in_same_package() {
        let id = DUP_GO_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("deslop-go-dup-{}-{id}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let src = r#"package util
func sumAlpha(items []string) int {
    total := 0
    for _, item := range items {
        clean := strings.TrimSpace(item)
        if clean != "" {
            total += len(clean)
        }
    }
    return total
}
func sumBeta(entries []string) int {
    acc := 0
    for _, entry := range entries {
        trimmed := strings.TrimSpace(entry)
        if trimmed != "" {
            acc += len(trimmed)
        }
    }
    return acc
}
"#;
        fs::write(dir.join("util.go"), src).unwrap();
        let files = vec![new_scanned_file(
            "util.go".into(),
            dir.join("util.go"),
            Lang::Go,
            FileScope::Production,
        )];
        let hits = scan_duplicate_go_helpers(&files, &files);
        let _ = fs::remove_dir_all(&dir);
        assert_eq!(hits.len(), 1, "hits: {hits:?}");
        assert_eq!(hits[0].rule_id, "GO_DUPLICATE_HELPER");
        assert!(hits[0].what.contains("sumAlpha"));
    }
}
