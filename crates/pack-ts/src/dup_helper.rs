//! Intra-package AST alpha-renaming duplicate private helper detector (`TS_DUPLICATE_HELPER`).

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use core_contract::types::{FileScope, Finding, Lang};
use core_scanner::fingerprint::compute_alpha_fingerprint;
use core_scanner::walker::{ScannedFile, read_file_text};
use core_scanner::workspace_roots::WorkspaceRoots;
use oxc_allocator::Allocator;
use oxc_ast::ast::{
    BindingIdentifier, Expression, IdentifierReference, Statement, VariableDeclarator,
};
use oxc_ast_visit::{Visit, walk};
use oxc_parser::Parser;
use oxc_span::SourceType;

use crate::rules_catalog::build_ts_finding;

const MIN_HELPER_STMTS: usize = 4;
const MIN_HELPER_TOKENS: usize = 18;

struct IndexedTsHelper<'a> {
    file: &'a ScannedFile,
    name: String,
    line: usize,
    normalized: String,
}

/// Scans production TypeScript files for non-trivial unexported top-level helpers in the same
/// package whose signatures and bodies match after alpha-renaming local bindings and parameters.
#[must_use]
pub(crate) fn scan_duplicate_ts_helpers(
    root: &Path,
    target_files: &[ScannedFile],
    all_files: &[ScannedFile],
) -> Vec<Finding> {
    let target_paths: BTreeSet<&str> = target_files.iter().map(|f| f.rel_path.as_str()).collect();
    let ts_roots = WorkspaceRoots::from_files(root, all_files);
    let mut sorted_roots: Vec<&str> = ts_roots.ts_roots().iter().map(String::as_str).collect();
    sorted_roots.sort_by_key(|r| std::cmp::Reverse(r.len()));

    let mut by_pkg: BTreeMap<&str, Vec<&ScannedFile>> = BTreeMap::new();
    for file in all_files {
        if file.lang == Lang::TypeScript && !file.is_manifest && file.scope == FileScope::Production
        {
            let pkg = sorted_roots
                .iter()
                .copied()
                .find(|r| {
                    r.is_empty()
                        || (file.rel_path.starts_with(*r)
                            && file.rel_path.as_bytes().get(r.len()) == Some(&b'/'))
                })
                .unwrap_or("");
            by_pkg.entry(pkg).or_default().push(file);
        }
    }

    let mut findings = Vec::new();
    for files in by_pkg.values() {
        let mut seen: BTreeMap<String, Vec<IndexedTsHelper<'_>>> = BTreeMap::new();
        for file in files {
            let Some(raw) = read_file_text(file) else {
                continue;
            };
            let source_type =
                SourceType::from_path(&file.rel_path).unwrap_or_else(|_| SourceType::ts());
            let allocator = Allocator::default();
            let ret = Parser::new(&allocator, raw, source_type).parse();
            if ret.panicked || !ret.errors.is_empty() {
                continue;
            }
            let comment_spans: Vec<(usize, usize)> = ret
                .program
                .comments
                .iter()
                .map(|c| (c.span.start as usize, c.span.end as usize))
                .collect();
            let raw_lines: Vec<&str> = raw.lines().collect();
            let mut helpers = Vec::new();

            for stmt in &ret.program.body {
                match stmt {
                    Statement::FunctionDeclaration(func) => {
                        if let Some(ref body) = func.body
                            && let Some(ref id) = func.id
                            && count_ts_stmts(body) >= MIN_HELPER_STMTS
                            && let Some(h) = fingerprint_ts_span(
                                raw,
                                &comment_spans,
                                id.name.as_str(),
                                id.span.start as usize,
                                func.params.span.start as usize,
                                body.span.end as usize,
                                stmt,
                            )
                        {
                            helpers.push(h);
                        }
                    }
                    Statement::VariableDeclaration(decl) if decl.declarations.len() == 1 => {
                        if let Some(first) = decl.declarations.first()
                            && let Some(h) =
                                fingerprint_arrow_decl(raw, &comment_spans, first, stmt)
                        {
                            helpers.push(h);
                        }
                    }
                    _ => {}
                }
            }

            for helper in helpers {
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
                        let mut f = build_ts_finding(
                            "TS_DUPLICATE_HELPER",
                            &file.rel_path,
                            helper.line,
                            snip,
                        );
                        f.what = format!(
                            "Private helper '{}' duplicates '{}' ({}:{}) after renaming local variables and parameters.",
                            helper.name, orig.name, orig.file.rel_path, orig.line
                        );
                        findings.push(f);
                    }
                } else {
                    seen.entry(helper.hash).or_default().push(IndexedTsHelper {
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

struct RawTsHelper {
    name: String,
    line: usize,
    hash: String,
    normalized: String,
}

fn fingerprint_arrow_decl(
    raw: &str,
    comment_spans: &[(usize, usize)],
    decl: &VariableDeclarator<'_>,
    stmt: &Statement<'_>,
) -> Option<RawTsHelper> {
    let oxc_ast::ast::BindingPatternKind::BindingIdentifier(ref id) = decl.id.kind else {
        return None;
    };
    let Some(Expression::ArrowFunctionExpression(ref arrow)) = decl.init else {
        return None;
    };
    if arrow.expression || count_ts_stmts(&arrow.body) < MIN_HELPER_STMTS {
        return None;
    }
    fingerprint_ts_span(
        raw,
        comment_spans,
        id.name.as_str(),
        id.span.start as usize,
        arrow.params.span.start as usize,
        arrow.body.span.end as usize,
        stmt,
    )
}

fn fingerprint_ts_span(
    raw: &str,
    all_comments: &[(usize, usize)],
    name: &str,
    name_offset: usize,
    base: usize,
    end: usize,
    stmt: &Statement<'_>,
) -> Option<RawTsHelper> {
    if base >= end {
        return None;
    }
    let slice = raw.get(base..end)?;
    let comments: Vec<(usize, usize)> = all_comments
        .iter()
        .filter_map(|&(s, e)| (s >= base && e <= end && s < e).then_some((s - base, e - base)))
        .collect();

    let mut collector = TsBinderCollector {
        base,
        end,
        binders: BTreeSet::new(),
        idents: Vec::new(),
    };
    collector.binders.insert(name.to_string());
    collector.visit_statement(stmt);

    let fp = compute_alpha_fingerprint(slice, &comments, &collector.idents, &collector.binders)?;
    if fp.token_count() < MIN_HELPER_TOKENS {
        return None;
    }
    let line = raw.get(..name_offset).map_or(1, |prefix| {
        prefix.bytes().filter(|&b| b == b'\n').count() + 1
    });
    Some(RawTsHelper {
        name: name.to_string(),
        line,
        hash: fp.hash().to_string(),
        normalized: fp.normalized().to_string(),
    })
}

fn count_ts_stmts(body: &oxc_ast::ast::FunctionBody<'_>) -> usize {
    let mut counter = TsStmtCounter { count: 0 };
    walk::walk_function_body(&mut counter, body);
    counter.count
}

struct TsStmtCounter {
    count: usize,
}

impl<'a> Visit<'a> for TsStmtCounter {
    fn visit_statement(&mut self, it: &Statement<'a>) {
        if !matches!(
            it,
            Statement::BlockStatement(_) | Statement::EmptyStatement(_)
        ) {
            self.count += 1;
        }
        walk::walk_statement(self, it);
    }

    fn visit_function(
        &mut self,
        _it: &oxc_ast::ast::Function<'a>,
        _flags: oxc_syntax::scope::ScopeFlags,
    ) {
        // Nested function bodies do not inflate the outer helper's statement count.
    }

    fn visit_arrow_function_expression(&mut self, _it: &oxc_ast::ast::ArrowFunctionExpression<'a>) {
        // Nested arrow bodies do not inflate the outer helper's statement count.
    }
}

struct TsBinderCollector {
    base: usize,
    end: usize,
    binders: BTreeSet<String>,
    idents: Vec<(usize, usize)>,
}

impl<'a> Visit<'a> for TsBinderCollector {
    fn visit_binding_identifier(&mut self, it: &BindingIdentifier<'a>) {
        self.binders.insert(it.name.to_string());
        let s = it.span.start as usize;
        // `BindingIdentifier::span()` can include adjacent TS type annotations on older oxc versions.
        let e = s.saturating_add(it.name.len());
        if s >= self.base && e <= self.end && s < e {
            self.idents.push((s - self.base, e - self.base));
        }
        walk::walk_binding_identifier(self, it);
    }

    fn visit_identifier_reference(&mut self, it: &IdentifierReference<'a>) {
        let s = it.span.start as usize;
        let e = s.saturating_add(it.name.len());
        if s >= self.base && e <= self.end && s < e {
            self.idents.push((s - self.base, e - self.base));
        }
        walk::walk_identifier_reference(self, it);
    }

    fn visit_object_property(&mut self, it: &oxc_ast::ast::ObjectProperty<'a>) {
        // Shorthand `{ a }` names an object property key, so keep it anchored.
        if it.shorthand {
            return;
        }
        if it.computed {
            self.visit_property_key(&it.key);
        }
        self.visit_expression(&it.value);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core_scanner::walker::new_scanned_file;
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    static DUP_TS_SEQ: AtomicU64 = AtomicU64::new(0);

    #[test]
    fn flags_renamed_private_ts_helpers_in_same_package() {
        let id = DUP_TS_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("deslop-ts-dup-{}-{id}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("src")).unwrap();
        let src = r#"
function sumAlpha(items: string[]): number {
  let total = 0;
  for (const item of items) {
    const clean = item.trim();
    if (clean.length > 0) {
      total += clean.length;
    }
  }
  return total;
}
function sumBeta(entries: string[]): number {
  let acc = 0;
  for (const entry of entries) {
    const trimmed = entry.trim();
    if (trimmed.length > 0) {
      acc += trimmed.length;
    }
  }
  return acc;
}
"#;
        fs::write(dir.join("src/util.ts"), src).unwrap();
        let files = vec![new_scanned_file(
            "src/util.ts".into(),
            dir.join("src/util.ts"),
            Lang::TypeScript,
            FileScope::Production,
        )];
        let hits = scan_duplicate_ts_helpers(&dir, &files, &files);
        let _ = fs::remove_dir_all(&dir);
        assert_eq!(hits.len(), 1, "hits: {hits:?}");
        assert_eq!(hits[0].rule_id, "TS_DUPLICATE_HELPER");
        assert!(hits[0].what.contains("sumAlpha"));
    }
}
