//! AST-backed checks for recurring architectural anti-patterns ("dirty tricks"):
//! - `RUST_POLLING_SLEEP_LOOP`: fixed short-interval `sleep(Duration::from_millis(1..=100))` inside `loop`/`while` without backoff.
//! - `RUST_SERDE_VALUE_ROUNDTRIP`: `serde_json::from_value(serde_json::to_value(...))`, `from_value(json!(...))`, or `to_value(...)` inside `impl Serialize`.
//! - `RUST_NESTED_LOCK_MAP`: `Mutex/RwLock<HashMap/BTreeMap<K, Arc<Mutex/RwLock<V>>>>` two-level lock nesting.

use std::collections::BTreeSet;

use core_contract::types::Finding;
use core_scanner::walker::ScannedFile;
use syn::spanned::Spanned;
use syn::visit::{self, Visit};
use syn::{
    Block, Expr, ExprAssign, ExprBinary, ExprCall, ExprLoop, ExprMethodCall, ExprWhile, File,
    GenericArgument, ItemImpl, Lit, Path, PathArguments, Type,
};

use crate::rules_catalog::make_finding;
use crate::strip::StrippedLine;

pub(crate) const MAX_SHORT_POLL_SLEEP_MS: u64 = 100;

/// Evaluates AST-level anti-dirty-trick rules on a parsed Rust file in production scope.
pub(crate) fn collect_dirty_trick_findings(
    file: &ScannedFile,
    raw_lines: &[&str],
    stripped: &[StrippedLine],
    parsed: &File,
    findings: &mut Vec<Finding>,
) {
    if !file.scope.is_production_code() {
        return;
    }
    let mut visitor = DirtyTricksVisitor {
        file,
        raw_lines,
        stripped,
        in_serialize_impl: false,
        emitted: BTreeSet::new(),
        findings,
    };
    visitor.visit_file(parsed);
}

struct DirtyTricksVisitor<'a> {
    file: &'a ScannedFile,
    raw_lines: &'a [&'a str],
    stripped: &'a [StrippedLine],
    in_serialize_impl: bool,
    emitted: BTreeSet<(&'static str, usize)>,
    findings: &'a mut Vec<Finding>,
}

impl DirtyTricksVisitor<'_> {
    fn emit(&mut self, rule_id: &'static str, line_no: usize) {
        if self
            .stripped
            .get(line_no.saturating_sub(1))
            .is_some_and(|l| l.in_test)
        {
            return;
        }
        if !self.emitted.insert((rule_id, line_no)) {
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

    fn inspect_poll_loop(&mut self, body: &Block) {
        if block_has_backoff(body) {
            return;
        }
        let mut finder = ShortSleepFinder { lines: Vec::new() };
        finder.visit_block(body);
        for line_no in finder.lines {
            self.emit("RUST_POLLING_SLEEP_LOOP", line_no);
        }
    }
}

impl<'ast> Visit<'ast> for DirtyTricksVisitor<'_> {
    fn visit_item_impl(&mut self, node: &'ast ItemImpl) {
        let prev = self.in_serialize_impl;
        if let Some((trait_path, _)) = &node.trait_
            && path_last_ident_is(trait_path, "Serialize")
        {
            self.in_serialize_impl = true;
        }
        visit::visit_item_impl(self, node);
        self.in_serialize_impl = prev;
    }

    fn visit_expr_loop(&mut self, node: &'ast ExprLoop) {
        self.inspect_poll_loop(&node.body);
        visit::visit_expr_loop(self, node);
    }

    fn visit_expr_while(&mut self, node: &'ast ExprWhile) {
        self.inspect_poll_loop(&node.body);
        visit::visit_expr_while(self, node);
    }

    fn visit_expr_call(&mut self, node: &'ast ExprCall) {
        if let Expr::Path(ep) = unwrap_parens(&node.func) {
            if is_serde_json_fn(&ep.path, "from_value")
                && let Some(arg) = node.args.first()
                && is_value_producer_expr(arg)
            {
                self.emit("RUST_SERDE_VALUE_ROUNDTRIP", node.span().start().line);
            } else if self.in_serialize_impl && is_serde_json_fn(&ep.path, "to_value") {
                self.emit("RUST_SERDE_VALUE_ROUNDTRIP", node.span().start().line);
            }
        }
        visit::visit_expr_call(self, node);
    }

    fn visit_type(&mut self, node: &'ast Type) {
        if is_nested_lock_map_type(node) {
            self.emit("RUST_NESTED_LOCK_MAP", node.span().start().line);
            // Do not recurse only into outer wrapper? Safe to keep visiting children
            // since emitted deduplicates per line.
        }
        visit::visit_type(self, node);
    }
}

fn unwrap_parens(mut expr: &Expr) -> &Expr {
    loop {
        match expr {
            Expr::Paren(p) => expr = &p.expr,
            _ => return expr,
        }
    }
}

fn unwrap_value_wrappers(mut expr: &Expr) -> &Expr {
    loop {
        match unwrap_parens(expr) {
            Expr::Try(t) => expr = &t.expr,
            Expr::Reference(r) => expr = &r.expr,
            Expr::MethodCall(mc)
                if (mc.method == "unwrap" && mc.args.is_empty())
                    || (mc.method == "expect" && mc.args.len() == 1)
                    || (mc.method == "clone" && mc.args.is_empty()) =>
            {
                expr = &mc.receiver;
            }
            other => return other,
        }
    }
}

fn path_last_ident_is(path: &Path, name: &str) -> bool {
    path.segments.last().is_some_and(|seg| seg.ident == name)
}

fn is_serde_json_fn(path: &Path, fn_name: &str) -> bool {
    let segs: Vec<&syn::Ident> = path.segments.iter().map(|s| &s.ident).collect();
    match segs.as_slice() {
        [a, b] => *a == "serde_json" && *b == fn_name,
        _ => false,
    }
}

fn is_value_producer_expr(expr: &Expr) -> bool {
    match unwrap_value_wrappers(expr) {
        Expr::Call(call) => match unwrap_parens(&call.func) {
            Expr::Path(ep) => is_serde_json_fn(&ep.path, "to_value"),
            _ => false,
        },
        Expr::Macro(m) => {
            path_last_ident_is(&m.mac.path, "json")
                && (m.mac.path.segments.len() == 1
                    || m.mac
                        .path
                        .segments
                        .first()
                        .is_some_and(|s| s.ident == "serde_json"))
        }
        _ => false,
    }
}

struct BackoffFinder {
    found: bool,
}

impl<'ast> Visit<'ast> for BackoffFinder {
    fn visit_expr_binary(&mut self, node: &'ast ExprBinary) {
        if matches!(node.op, syn::BinOp::MulAssign(_)) {
            self.found = true;
            return;
        }
        visit::visit_expr_binary(self, node);
    }

    fn visit_expr_method_call(&mut self, node: &'ast ExprMethodCall) {
        if matches!(
            node.method.to_string().as_str(),
            "saturating_mul" | "checked_mul" | "min"
        ) {
            self.found = true;
            return;
        }
        visit::visit_expr_method_call(self, node);
    }

    fn visit_expr_assign(&mut self, node: &'ast ExprAssign) {
        if let Expr::Binary(bin) = unwrap_parens(&node.right)
            && matches!(bin.op, syn::BinOp::Mul(_))
        {
            self.found = true;
            return;
        }
        visit::visit_expr_assign(self, node);
    }

    fn visit_expr_loop(&mut self, _node: &'ast ExprLoop) {}
    fn visit_expr_while(&mut self, _node: &'ast ExprWhile) {}
}

fn block_has_backoff(body: &Block) -> bool {
    let mut finder = BackoffFinder { found: false };
    finder.visit_block(body);
    finder.found
}

struct ShortSleepFinder {
    lines: Vec<usize>,
}

impl<'ast> Visit<'ast> for ShortSleepFinder {
    fn visit_expr_call(&mut self, node: &'ast ExprCall) {
        if let Expr::Path(ep) = unwrap_parens(&node.func)
            && path_last_ident_is(&ep.path, "sleep")
            && node.args.len() == 1
            && is_short_millis_duration(&node.args[0])
        {
            self.lines.push(node.span().start().line);
        }
        visit::visit_expr_call(self, node);
    }

    // Do not attribute sleeps inside nested loops or closures to the outer loop.
    fn visit_expr_loop(&mut self, _node: &'ast ExprLoop) {}
    fn visit_expr_while(&mut self, _node: &'ast ExprWhile) {}
    fn visit_expr_closure(&mut self, _node: &'ast syn::ExprClosure) {}
    fn visit_item(&mut self, _node: &'ast syn::Item) {}
}

fn is_short_millis_duration(expr: &Expr) -> bool {
    let Expr::Call(call) = unwrap_parens(expr) else {
        return false;
    };
    let Expr::Path(ep) = unwrap_parens(&call.func) else {
        return false;
    };
    let segs: Vec<&syn::Ident> = ep.path.segments.iter().map(|s| &s.ident).collect();
    let is_from_millis = match segs.as_slice() {
        [d, m] => *d == "Duration" && *m == "from_millis",
        [.., d, m] => *d == "Duration" && *m == "from_millis",
        _ => false,
    };
    if !is_from_millis || call.args.len() != 1 {
        return false;
    }
    let Expr::Lit(lit) = unwrap_parens(&call.args[0]) else {
        return false;
    };
    let Lit::Int(int_lit) = &lit.lit else {
        return false;
    };
    matches!(
        int_lit.base10_parse::<u64>(),
        Ok(ms) if (1..=MAX_SHORT_POLL_SLEEP_MS).contains(&ms)
    )
}

fn is_lock_wrapper_ident(ident: &syn::Ident) -> bool {
    ident == "Mutex" || ident == "RwLock" || ident == "AsyncMutex" || ident == "StdMutex"
}

fn first_generic_type(seg: &syn::PathSegment) -> Option<&Type> {
    let PathArguments::AngleBracketed(args) = &seg.arguments else {
        return None;
    };
    args.args.iter().find_map(|arg| match arg {
        GenericArgument::Type(ty) => Some(ty),
        _ => None,
    })
}

fn second_generic_type(seg: &syn::PathSegment) -> Option<&Type> {
    let PathArguments::AngleBracketed(args) = &seg.arguments else {
        return None;
    };
    args.args
        .iter()
        .filter_map(|arg| match arg {
            GenericArgument::Type(ty) => Some(ty),
            _ => None,
        })
        .nth(1)
}

fn is_arc_of_lock(ty: &Type) -> bool {
    let Type::Path(tp) = ty else {
        return false;
    };
    let Some(arc_seg) = tp.path.segments.last() else {
        return false;
    };
    if arc_seg.ident != "Arc" {
        return false;
    }
    let Some(Type::Path(inner_tp)) = first_generic_type(arc_seg) else {
        return false;
    };
    let Some(lock_seg) = inner_tp.path.segments.last() else {
        return false;
    };
    if !is_lock_wrapper_ident(&lock_seg.ident) {
        return false;
    }
    // Exclude unit-lock per-key single-flight tables (`Mutex<HashMap<K, Arc<Mutex<()>>>>`).
    !matches!(
        first_generic_type(lock_seg),
        Some(Type::Tuple(tup)) if tup.elems.is_empty()
    )
}

fn is_nested_lock_map_type(ty: &Type) -> bool {
    let Type::Path(tp) = ty else {
        return false;
    };
    let Some(outer_seg) = tp.path.segments.last() else {
        return false;
    };
    if !is_lock_wrapper_ident(&outer_seg.ident) {
        return false;
    }
    let Some(Type::Path(map_tp)) = first_generic_type(outer_seg) else {
        return false;
    };
    let Some(map_seg) = map_tp.path.segments.last() else {
        return false;
    };
    if map_seg.ident != "HashMap" && map_seg.ident != "BTreeMap" {
        return false;
    }
    second_generic_type(map_seg).is_some_and(is_arc_of_lock)
}
