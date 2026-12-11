//! AST-backed async checks (`RUST_MUTEX_ACROSS_AWAIT`, `RUST_BLOCKING_IN_ASYNC`)
//! avoiding false positives from `spawn_blocking` closures, inner lock scopes, and chained temporaries.

use std::collections::BTreeSet;

use core_contract::types::Finding;
use core_scanner::walker::ScannedFile;
use syn::spanned::Spanned;
use syn::visit::{self, Visit};
use syn::{
    Block, Expr, ExprAsync, ExprAwait, ExprCall, ExprClosure, File, ImplItemFn, Item, ItemFn, Pat,
    Path, Stmt, TraitItemFn,
};

use crate::ast::regions::has_test_attr;
use crate::scan_checks::make_finding;
use crate::strip::StrippedLine;

/// Scans a parsed Rust AST for async blocking calls and `std::sync` lock guards held across `.await`.
pub(crate) fn collect_async_findings(
    file: &ScannedFile,
    raw_lines: &[&str],
    stripped: &[StrippedLine],
    parsed: &File,
    full_code: &str,
    findings: &mut Vec<Finding>,
) {
    if !file.scope.is_production_code() {
        return;
    }
    let check_mutex = full_code.contains("std::sync::Mutex")
        || full_code.contains("std::sync::RwLock")
        || full_code.contains("use std::sync::{");
    let mut visitor = AsyncRulesVisitor {
        file,
        raw_lines,
        stripped,
        check_mutex,
        uses_std_fs: full_code.contains("use std::fs"),
        uses_std_thread: full_code.contains("use std::thread"),
        async_depth: 0,
        reported_blocking_lines: BTreeSet::new(),
        findings,
    };
    visitor.visit_file(parsed);
}

struct AsyncRulesVisitor<'a> {
    file: &'a ScannedFile,
    raw_lines: &'a [&'a str],
    stripped: &'a [StrippedLine],
    check_mutex: bool,
    uses_std_fs: bool,
    uses_std_thread: bool,
    async_depth: usize,
    reported_blocking_lines: BTreeSet<usize>,
    findings: &'a mut Vec<Finding>,
}

impl AsyncRulesVisitor<'_> {
    fn emit(&mut self, rule_id: &'static str, line_no: usize) {
        if line_no == 0 || is_test_line(self.stripped, line_no) {
            return;
        }
        let raw_line = self
            .raw_lines
            .get(line_no.saturating_sub(1))
            .copied()
            .unwrap_or("")
            .trim();
        self.findings
            .push(make_finding(rule_id, self.file, line_no, raw_line));
    }

    fn scan_mutex_block(&mut self, block: &Block) {
        let mut live: Vec<(String, usize)> = Vec::new();
        for stmt in &block.stmts {
            if !live.is_empty() && stmt_contains_await(stmt) {
                let to_emit: Vec<usize> = live.drain(..).map(|(_, line)| line).collect();
                for let_line in to_emit {
                    self.emit("RUST_MUTEX_ACROSS_AWAIT", let_line);
                }
            }
            if let Some(dropped) = stmt_dropped_ident(stmt) {
                live.retain(|(name, _)| name != &dropped);
            }
            if let Some(binding) = stmt_guard_binding(stmt) {
                live.push(binding);
            }
        }
    }
}

impl<'ast> Visit<'ast> for AsyncRulesVisitor<'_> {
    fn visit_item(&mut self, item: &'ast Item) {
        let test_item = match item {
            Item::Mod(m) => has_test_attr(&m.attrs),
            Item::Fn(f) => has_test_attr(&f.attrs),
            Item::Impl(i) => has_test_attr(&i.attrs),
            Item::Trait(t) => has_test_attr(&t.attrs),
            _ => false,
        };
        if test_item {
            return;
        }
        visit::visit_item(self, item);
    }

    fn visit_item_fn(&mut self, node: &'ast ItemFn) {
        if has_test_attr(&node.attrs) {
            return;
        }
        let prev = self.async_depth;
        if node.sig.asyncness.is_some() {
            self.async_depth += 1;
        } else {
            self.async_depth = 0;
        }
        visit::visit_item_fn(self, node);
        self.async_depth = prev;
    }

    fn visit_impl_item_fn(&mut self, node: &'ast ImplItemFn) {
        if has_test_attr(&node.attrs) {
            return;
        }
        let prev = self.async_depth;
        if node.sig.asyncness.is_some() {
            self.async_depth += 1;
        } else {
            self.async_depth = 0;
        }
        visit::visit_impl_item_fn(self, node);
        self.async_depth = prev;
    }

    fn visit_trait_item_fn(&mut self, node: &'ast TraitItemFn) {
        if has_test_attr(&node.attrs) {
            return;
        }
        let prev = self.async_depth;
        if node.sig.asyncness.is_some() {
            self.async_depth += 1;
        } else {
            self.async_depth = 0;
        }
        visit::visit_trait_item_fn(self, node);
        self.async_depth = prev;
    }

    fn visit_expr_async(&mut self, node: &'ast ExprAsync) {
        self.async_depth += 1;
        visit::visit_expr_async(self, node);
        self.async_depth = self.async_depth.saturating_sub(1);
    }

    fn visit_expr_closure(&mut self, node: &'ast ExprClosure) {
        let prev = self.async_depth;
        if node.asyncness.is_some() {
            self.async_depth += 1;
        } else {
            self.async_depth = 0;
        }
        visit::visit_expr_closure(self, node);
        self.async_depth = prev;
    }

    fn visit_block(&mut self, node: &'ast Block) {
        if self.async_depth > 0 && self.check_mutex {
            self.scan_mutex_block(node);
        }
        visit::visit_block(self, node);
    }

    fn visit_expr_call(&mut self, node: &'ast ExprCall) {
        if self.async_depth > 0
            && let Expr::Path(ep) = &*node.func
            && self.is_blocking_path(&ep.path)
        {
            let line_no = node.span().start().line;
            if line_no > 0
                && !is_test_line(self.stripped, line_no)
                && self.reported_blocking_lines.insert(line_no)
            {
                self.emit("RUST_BLOCKING_IN_ASYNC", line_no);
            }
        }
        visit::visit_expr_call(self, node);
    }
}

impl AsyncRulesVisitor<'_> {
    fn is_blocking_path(&self, path: &Path) -> bool {
        let mut segs = path.segments.iter().map(|s| &s.ident);
        let Some(s0) = segs.next() else {
            return false;
        };
        let Some(s1) = segs.next() else {
            return false;
        };
        let s2 = segs.next();
        let extra = segs.next().is_some();

        if s0 == "std" && s1 == "fs" && s2.is_some() {
            return true;
        }
        if s0 == "std" && s1 == "thread" && s2.is_some_and(|id| id == "sleep") && !extra {
            return true;
        }
        if self.uses_std_fs && s0 == "fs" && s2.is_none() {
            return true;
        }
        self.uses_std_thread && s0 == "thread" && s1 == "sleep" && s2.is_none()
    }
}

fn is_test_line(stripped: &[StrippedLine], line_no: usize) -> bool {
    stripped
        .get(line_no.saturating_sub(1))
        .is_some_and(|l| l.in_test)
}

struct AwaitFinder {
    found: bool,
}

impl<'ast> Visit<'ast> for AwaitFinder {
    fn visit_expr_await(&mut self, _node: &'ast ExprAwait) {
        self.found = true;
    }

    fn visit_expr_closure(&mut self, _node: &'ast ExprClosure) {}

    fn visit_expr_async(&mut self, _node: &'ast ExprAsync) {}

    fn visit_item(&mut self, _node: &'ast Item) {}
}

fn stmt_contains_await(stmt: &Stmt) -> bool {
    let mut finder = AwaitFinder { found: false };
    finder.visit_stmt(stmt);
    finder.found
}

fn expr_contains_await(expr: &Expr) -> bool {
    let mut finder = AwaitFinder { found: false };
    finder.visit_expr(expr);
    finder.found
}

fn stmt_dropped_ident(stmt: &Stmt) -> Option<String> {
    let expr = match stmt {
        Stmt::Expr(e, _) => e,
        _ => return None,
    };
    let Expr::Call(call) = unwrap_expr_parens(expr) else {
        return None;
    };
    let Expr::Path(func_path) = unwrap_expr_parens(&call.func) else {
        return None;
    };
    if !func_path
        .path
        .segments
        .last()
        .is_some_and(|s| s.ident == "drop")
        || call.args.len() != 1
    {
        return None;
    }
    let arg = unwrap_expr_parens(&call.args[0]);
    let Expr::Path(arg_path) = arg else {
        return None;
    };
    arg_path.path.get_ident().map(ToString::to_string)
}

fn stmt_guard_binding(stmt: &Stmt) -> Option<(String, usize)> {
    let Stmt::Local(local) = stmt else {
        return None;
    };
    let init = local.init.as_ref()?;
    let binding = extract_binding_ident(&local.pat)?;
    if expr_contains_await(&init.expr) {
        return None;
    }
    let core_expr = unwrap_guard_wrappers(&init.expr);
    let Expr::MethodCall(call) = core_expr else {
        return None;
    };
    if !call.args.is_empty() {
        return None;
    }
    if call.method == "lock" || call.method == "read" || call.method == "write" {
        Some((binding, local.span().start().line))
    } else {
        None
    }
}

fn extract_binding_ident(mut pat: &Pat) -> Option<String> {
    loop {
        match pat {
            Pat::Ident(pi) => return Some(pi.ident.to_string()),
            Pat::Type(pt) => pat = &pt.pat,
            _ => return None,
        }
    }
}

fn unwrap_expr_parens(mut expr: &Expr) -> &Expr {
    loop {
        match expr {
            Expr::Paren(p) => expr = &p.expr,
            Expr::Group(g) => expr = &g.expr,
            _ => return expr,
        }
    }
}

fn unwrap_guard_wrappers(mut expr: &Expr) -> &Expr {
    loop {
        match unwrap_expr_parens(expr) {
            Expr::Try(t) => expr = &t.expr,
            Expr::MethodCall(mc)
                if (mc.method == "unwrap" && mc.args.is_empty())
                    || (mc.method == "expect" && mc.args.len() == 1) =>
            {
                expr = &mc.receiver;
            }
            other => return other,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::regions::strip_rust_with_parsed_ast;
    use core_contract::types::{FileScope, Lang};
    use core_scanner::walker::new_scanned_file;

    fn scan_async_src(src: &str) -> Vec<Finding> {
        let file = new_scanned_file(
            "src/lib.rs".to_string(),
            "src/lib.rs".into(),
            Lang::Rust,
            FileScope::Production,
        );
        let raw_lines: Vec<&str> = src.lines().collect();
        let parsed = syn::parse_file(src).unwrap();
        let stripped = strip_rust_with_parsed_ast(src, Some(&parsed));
        let full_code: String = stripped
            .iter()
            .filter(|l| !l.in_test)
            .map(|l| l.code.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        let mut findings = Vec::new();
        collect_async_findings(
            &file,
            &raw_lines,
            &stripped,
            &parsed,
            &full_code,
            &mut findings,
        );
        findings
    }

    #[test]
    fn flags_mutex_across_await_basic_multiline_and_nested_if() {
        let basic = "async fn f(m: &std::sync::Mutex<i32>) {\n    let _g = m.lock();\n    fetch().await;\n}\n";
        let hits = scan_async_src(basic);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].rule_id, "RUST_MUTEX_ACROSS_AWAIT");
        assert_eq!(hits[0].line, 2);

        let multiline = "async fn f(m: &std::sync::Mutex<i32>) {\n    let g = m\n        .lock()\n        .unwrap();\n    fetch().await;\n}\n";
        let multi_hits = scan_async_src(multiline);
        assert_eq!(multi_hits.len(), 1);
        assert_eq!(multi_hits[0].rule_id, "RUST_MUTEX_ACROSS_AWAIT");
        assert_eq!(multi_hits[0].line, 2);

        let nested_if = "async fn f(m: &std::sync::Mutex<i32>, ok: bool) {\n    let g = m.lock();\n    if ok {\n        fetch().await;\n    }\n    let _ = g;\n}\n";
        let nested_hits = scan_async_src(nested_if);
        assert_eq!(nested_hits.len(), 1);
        assert_eq!(nested_hits[0].rule_id, "RUST_MUTEX_ACROSS_AWAIT");
        assert_eq!(nested_hits[0].line, 2);
    }

    #[test]
    fn ignores_safe_mutex_patterns() {
        let chained = "async fn f(m: &std::sync::Mutex<Vec<u8>>) {\n    let n = m.lock().unwrap().len();\n    fetch(n).await;\n}\n";
        assert!(scan_async_src(chained).is_empty());

        let dropped = "async fn f(m: &std::sync::Mutex<i32>) {\n    let g = m.lock().unwrap();\n    let _v = *g;\n    drop(g);\n    fetch().await;\n}\n";
        assert!(scan_async_src(dropped).is_empty());

        let tokio_lock = "async fn f(m: &tokio::sync::Mutex<i32>) {\n    let _g = m.lock().await;\n    fetch().await;\n}\n";
        assert!(scan_async_src(tokio_lock).is_empty());

        let sync_fn = "fn f(m: &std::sync::Mutex<i32>) {\n    let _g = m.lock();\n}\n";
        assert!(scan_async_src(sync_fn).is_empty());

        let inner_scope = "async fn f(m: &std::sync::Mutex<i32>) {\n    {\n        let _g = m.lock();\n    }\n    fetch().await;\n}\n";
        assert!(scan_async_src(inner_scope).is_empty());
    }

    #[test]
    fn flags_blocking_in_async_and_allows_spawn_blocking_closure() {
        let std_fs = "async fn f() {\n    let _ = std::fs::read(\"a\");\n}\n";
        let h1 = scan_async_src(std_fs);
        assert_eq!(h1.len(), 1);
        assert_eq!(h1[0].rule_id, "RUST_BLOCKING_IN_ASYNC");

        let imported_fs = "use std::fs;\nasync fn f() {\n    let _ = fs::read(\"a\");\n}\n";
        let h2 = scan_async_src(imported_fs);
        assert_eq!(h2.len(), 1);
        assert_eq!(h2[0].rule_id, "RUST_BLOCKING_IN_ASYNC");

        let spawn_blocking = "async fn f() {\n    let _ = tokio::task::spawn_blocking(|| std::fs::read(\"a\"));\n}\n";
        assert!(scan_async_src(spawn_blocking).is_empty());

        let sync_only = "fn f() {\n    let _ = std::fs::read(\"a\");\n}\n";
        assert!(scan_async_src(sync_only).is_empty());

        let tokio_fs = "async fn f() {\n    let _ = tokio::fs::read(\"a\").await;\n}\n";
        assert!(scan_async_src(tokio_fs).is_empty());
    }
}
