//! AST-backed async checks (`RUST_MUTEX_ACROSS_AWAIT`, `RUST_BLOCKING_IN_ASYNC`)
//! avoiding false positives from `spawn_blocking` closures, inner lock scopes, and chained temporaries.

use std::collections::BTreeSet;

use core_contract::types::Finding;
use core_scanner::walker::ScannedFile;
use syn::spanned::Spanned;
use syn::visit::{self, Visit};
use syn::{
    Block, Expr, ExprAsync, ExprAwait, ExprCall, ExprClosure, File, ImplItemFn, Item, ItemFn,
    ItemMacro, Macro, Pat, Path, Stmt, TraitItemFn,
};

use crate::ast::macro_descent::{
    MAX_MACRO_DEPTH, ParsedMacroBody, parse_macro_body, visit_item_macro_body,
    visit_parsed_macro_body,
};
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
        macro_depth: 0,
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
    macro_depth: u8,
    reported_blocking_lines: BTreeSet<usize>,
    findings: &'a mut Vec<Finding>,
}

impl AsyncRulesVisitor<'_> {
    fn emit(&mut self, rule_id: &'static str, line_no: usize) {
        if is_test_line(self.stripped, line_no) {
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

    fn with_async_scope(
        &mut self,
        asyncness: Option<syn::token::Async>,
        f: impl FnOnce(&mut Self),
    ) {
        let prev = self.async_depth;
        if asyncness.is_some() {
            self.async_depth += 1;
        } else {
            self.async_depth = 0;
        }
        f(self);
        self.async_depth = prev;
    }

    fn scan_mutex_stmts(&mut self, stmts: &[Stmt]) {
        let mut live: Vec<(String, usize)> = Vec::new();
        for stmt in stmts {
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
    fn visit_item_fn(&mut self, node: &'ast ItemFn) {
        self.with_async_scope(node.sig.asyncness, |s| {
            visit::visit_item_fn(s, node);
        });
    }

    fn visit_impl_item_fn(&mut self, node: &'ast ImplItemFn) {
        self.with_async_scope(node.sig.asyncness, |s| {
            visit::visit_impl_item_fn(s, node);
        });
    }

    fn visit_trait_item_fn(&mut self, node: &'ast TraitItemFn) {
        self.with_async_scope(node.sig.asyncness, |s| {
            visit::visit_trait_item_fn(s, node);
        });
    }

    fn visit_expr_async(&mut self, node: &'ast ExprAsync) {
        self.async_depth += 1;
        visit::visit_expr_async(self, node);
        self.async_depth = self.async_depth.saturating_sub(1);
    }

    fn visit_expr_closure(&mut self, node: &'ast ExprClosure) {
        self.with_async_scope(node.asyncness, |s| {
            visit::visit_expr_closure(s, node);
        });
    }

    fn visit_block(&mut self, node: &'ast Block) {
        if self.async_depth > 0 && self.check_mutex {
            self.scan_mutex_stmts(&node.stmts);
        }
        visit::visit_block(self, node);
    }

    fn visit_item_macro(&mut self, node: &'ast ItemMacro) {
        visit_item_macro_body(self, node);
    }

    fn visit_macro(&mut self, mac: &'ast Macro) {
        if self.macro_depth >= MAX_MACRO_DEPTH {
            return;
        }
        let Some(body) = parse_macro_body(mac) else {
            return;
        };
        self.macro_depth += 1;
        match &body {
            ParsedMacroBody::Stmts(stmts) => {
                if self.async_depth > 0 && self.check_mutex {
                    self.scan_mutex_stmts(stmts);
                }
                for stmt in stmts {
                    self.visit_stmt(stmt);
                }
            }
            ParsedMacroBody::File(_) | ParsedMacroBody::Exprs(_) => {
                visit_parsed_macro_body(self, &body);
            }
        }
        self.macro_depth -= 1;
    }

    fn visit_expr_call(&mut self, node: &'ast ExprCall) {
        if self.async_depth > 0
            && let Expr::Path(ep) = &*node.func
            && self.is_blocking_path(&ep.path)
        {
            let line_no = node.span().start().line;
            if !is_test_line(self.stripped, line_no) && self.reported_blocking_lines.insert(line_no)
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
mod tests;
