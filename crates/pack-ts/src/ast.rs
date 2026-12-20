//! AST-backed TypeScript/TSX D0 rule scanner built on `oxc_parser` with transparent lexical fallback.

use std::collections::BTreeSet;

use core_contract::types::Finding;
use core_ratchet::reason::validate_reason;
use core_scanner::walker::ScannedFile;
use oxc_allocator::Allocator;
use oxc_ast::ast::{
    Argument, ArrowFunctionExpression, BindingPatternKind, CallExpression, CatchClause, Expression,
    ForOfStatement, Function, FunctionBody, LogicalExpression, LogicalOperator, MemberExpression,
    Statement, TSAsExpression, TSType, TSTypeAssertion, TryStatement, UnaryExpression,
    UnaryOperator,
};
use oxc_ast_visit::{Visit, walk};
use oxc_parser::Parser;
use oxc_span::{GetSpan, SourceType};
use oxc_syntax::scope::ScopeFlags;

use crate::rules_catalog::build_ts_finding;

/// Attempts `oxc_parser` AST evaluation on `raw`, returning `None` when syntax errors
/// or panics occur so `scan_source` falls back cleanly to lexical checks.
pub(crate) fn scan_ts_ast(
    file: &ScannedFile,
    raw: &str,
    raw_lines: &[&str],
) -> Option<Vec<Finding>> {
    let source_type = SourceType::from_path(&file.rel_path).unwrap_or_else(|_| SourceType::ts());
    let allocator = Allocator::default();
    let ret = Parser::new(&allocator, raw, source_type).parse();
    if ret.panicked || !ret.errors.is_empty() {
        return None;
    }

    let lines = LineIndex::new(raw);
    let mut visitor = TsAstVisitor {
        file,
        raw_lines,
        lines,
        emitted: BTreeSet::new(),
        findings: Vec::new(),
    };
    visitor.visit_program(&ret.program);
    Some(visitor.findings)
}

struct LineIndex {
    starts: Vec<usize>,
}

impl LineIndex {
    fn new(raw: &str) -> Self {
        let mut starts = Vec::with_capacity(128);
        starts.push(0);
        for (idx, _) in raw.match_indices('\n') {
            starts.push(idx + 1);
        }
        Self { starts }
    }

    fn line_of(&self, offset: u32) -> usize {
        self.starts
            .partition_point(|&s| s <= offset as usize)
            .max(1)
    }
}

struct TsAstVisitor<'src> {
    file: &'src ScannedFile,
    raw_lines: &'src [&'src str],
    lines: LineIndex,
    emitted: BTreeSet<(&'static str, usize)>,
    findings: Vec<Finding>,
}

impl TsAstVisitor<'_> {
    fn emit(&mut self, rule_id: &'static str, span_start: u32) {
        let line_no = self.lines.line_of(span_start);
        if self.emitted.insert((rule_id, line_no)) {
            let snip = self
                .raw_lines
                .get(line_no.saturating_sub(1))
                .copied()
                .unwrap_or("")
                .trim();
            self.findings.push(build_ts_finding(
                rule_id,
                &self.file.rel_path,
                line_no,
                snip,
            ));
        }
    }
}

impl<'a> Visit<'a> for TsAstVisitor<'_> {
    fn visit_ts_type(&mut self, it: &TSType<'a>) {
        if matches!(it, TSType::TSAnyKeyword(_)) {
            self.emit("TS_EXPLICIT_ANY", it.span().start);
        }
        walk::walk_ts_type(self, it);
    }

    fn visit_catch_clause(&mut self, it: &CatchClause<'a>) {
        if it.body.body.is_empty() {
            self.emit("TS_EMPTY_CATCH", it.span.start);
        }
        walk::walk_catch_clause(self, it);
    }

    fn visit_try_statement(&mut self, it: &TryStatement<'a>) {
        if it.finalizer.is_none()
            && let Some(ref handler) = it.handler
            && handler.body.body.len() == 1
            && let Some(ref param) = handler.param
            && let BindingPatternKind::BindingIdentifier(ref bind_id) = param.pattern.kind
            && let Some(Statement::ThrowStatement(throw_stmt)) = handler.body.body.first()
            && let Expression::Identifier(thrown_id) = strip_parens(&throw_stmt.argument)
            && thrown_id.name == bind_id.name
        {
            self.emit("TS_REDUNDANT_CATCH", handler.span.start);
        }
        walk::walk_try_statement(self, it);
    }

    fn visit_function(&mut self, it: &Function<'a>, flags: ScopeFlags) {
        if it.r#async
            && !it.generator
            && let Some(body) = &it.body
            && !body_contains_await(body)
        {
            self.emit("TS_ASYNC_NO_AWAIT", it.span.start);
        }
        walk::walk_function(self, it, flags);
    }

    fn visit_arrow_function_expression(&mut self, it: &ArrowFunctionExpression<'a>) {
        if it.r#async && !body_contains_await(&it.body) {
            self.emit("TS_ASYNC_NO_AWAIT", it.span.start);
        }
        walk::walk_arrow_function_expression(self, it);
    }

    fn visit_unary_expression(&mut self, it: &UnaryExpression<'a>) {
        if it.operator == UnaryOperator::Void && is_unhandled_promise_call(&it.argument) {
            self.emit("TS_VOIDED_PROMISE", it.span.start);
        }
        walk::walk_unary_expression(self, it);
    }

    fn visit_call_expression(&mut self, it: &CallExpression<'a>) {
        if let Some((obj, prop)) = static_member_names(&it.callee) {
            if obj == "console" && (prop == "log" || prop == "debug") {
                self.emit("TS_CONSOLE_IN_PROD", it.span.start);
            }
            if obj == "JSON"
                && prop == "parse"
                && it.arguments.first().and_then(Argument::as_expression).is_some_and(
                    |arg| matches!(strip_parens(arg), Expression::CallExpression(inner) if matches!(static_member_names(&inner.callee), Some(("JSON", "stringify")))),
                )
            {
                self.emit("TS_JSON_DEEP_CLONE", it.span.start);
            }
        }
        if callee_method_name(&it.callee) == Some("sort") && it.arguments.is_empty() {
            self.emit("TS_SORT_NO_COMPARATOR", it.span.start);
        }
        walk::walk_call_expression(self, it);
    }

    fn visit_logical_expression(&mut self, it: &LogicalExpression<'a>) {
        if matches!(it.operator, LogicalOperator::Or | LogicalOperator::Coalesce)
            && is_secret_env_lookup(&it.left)
            && is_non_empty_string_expr(&it.right)
        {
            self.emit("TS_HARDCODED_FALLBACK_SECRET", it.span.start);
        }
        walk::walk_logical_expression(self, it);
    }

    fn visit_ts_as_expression(&mut self, it: &TSAsExpression<'a>) {
        self.check_type_launder(it.span.start, &it.expression, &it.type_annotation);
        walk::walk_ts_as_expression(self, it);
    }

    fn visit_ts_type_assertion(&mut self, it: &TSTypeAssertion<'a>) {
        self.check_type_launder(it.span.start, &it.expression, &it.type_annotation);
        walk::walk_ts_type_assertion(self, it);
    }
}

impl TsAstVisitor<'_> {
    fn check_type_launder(
        &mut self,
        span_start: u32,
        inner_expr: &Expression<'_>,
        outer_ty: &TSType<'_>,
    ) {
        if is_top_type_keyword(outer_ty) {
            return;
        }
        let inner_is_top = match strip_parens(inner_expr) {
            Expression::TSAsExpression(inner_as) => is_top_type_keyword(&inner_as.type_annotation),
            Expression::TSTypeAssertion(inner_cast) => {
                is_top_type_keyword(&inner_cast.type_annotation)
            }
            _ => false,
        };
        if inner_is_top {
            let line_no = self.lines.line_of(span_start);
            if !has_ts_safety_comment(self.raw_lines, line_no) {
                self.emit("TS_TYPE_LAUNDERING", span_start);
            }
        }
    }
}

fn is_top_type_keyword(ty: &TSType<'_>) -> bool {
    matches!(ty, TSType::TSUnknownKeyword(_) | TSType::TSAnyKeyword(_))
}

pub(crate) fn has_ts_safety_comment(raw_lines: &[&str], line_no: usize) -> bool {
    let cur = raw_lines
        .get(line_no.saturating_sub(1))
        .copied()
        .unwrap_or("");
    let prev = if line_no >= 2 {
        raw_lines.get(line_no - 2).copied().unwrap_or("")
    } else {
        ""
    };
    line_has_valid_safety_reason(cur) || line_has_valid_safety_reason(prev)
}

fn line_has_valid_safety_reason(line: &str) -> bool {
    let Some(pos) = line.find("//") else {
        return false;
    };
    let comment = line[pos + 2..].trim_start();
    let Some(after) = comment.strip_prefix("SAFETY:") else {
        return false;
    };
    validate_reason(after.trim()).is_ok()
}

struct AwaitScanner {
    found: bool,
}

impl<'a> Visit<'a> for AwaitScanner {
    fn visit_await_expression(&mut self, _it: &oxc_ast::ast::AwaitExpression<'a>) {
        self.found = true;
    }

    fn visit_for_of_statement(&mut self, it: &ForOfStatement<'a>) {
        if it.r#await {
            self.found = true;
            return;
        }
        walk::walk_for_of_statement(self, it);
    }

    fn visit_function(&mut self, _it: &Function<'a>, _flags: ScopeFlags) {}

    fn visit_arrow_function_expression(&mut self, _it: &ArrowFunctionExpression<'a>) {}

    fn visit_ts_type(&mut self, _it: &TSType<'a>) {}
}

fn body_contains_await(body: &FunctionBody<'_>) -> bool {
    let mut scanner = AwaitScanner { found: false };
    walk::walk_function_body(&mut scanner, body);
    scanner.found
}

fn strip_parens<'a>(mut expr: &'a Expression<'a>) -> &'a Expression<'a> {
    while let Expression::ParenthesizedExpression(paren) = expr {
        expr = &paren.expression;
    }
    expr
}

fn static_member_names<'a>(expr: &'a Expression<'a>) -> Option<(&'a str, &'a str)> {
    let Expression::StaticMemberExpression(member) = strip_parens(expr) else {
        return None;
    };
    let Expression::Identifier(obj) = strip_parens(&member.object) else {
        return None;
    };
    Some((obj.name.as_str(), member.property.name.as_str()))
}

fn callee_method_name<'a>(expr: &'a Expression<'a>) -> Option<&'a str> {
    let Expression::StaticMemberExpression(member) = strip_parens(expr) else {
        return None;
    };
    Some(member.property.name.as_str())
}

fn is_unhandled_promise_call(expr: &Expression<'_>) -> bool {
    let mut cur = strip_parens(expr);
    let mut saw_call = false;
    loop {
        match cur {
            Expression::CallExpression(call) => {
                saw_call = true;
                let callee = strip_parens(&call.callee);
                if let Expression::StaticMemberExpression(member) = callee {
                    let method = member.property.name.as_str();
                    if method == "catch" || (method == "then" && call.arguments.len() >= 2) {
                        return false;
                    }
                    cur = strip_parens(&member.object);
                    continue;
                }
                return true;
            }
            Expression::ChainExpression(chain) => {
                if let oxc_ast::ast::ChainElement::CallExpression(call) = &chain.expression {
                    saw_call = true;
                    if let Expression::StaticMemberExpression(member) = strip_parens(&call.callee) {
                        let method = member.property.name.as_str();
                        if method == "catch" || (method == "then" && call.arguments.len() >= 2) {
                            return false;
                        }
                        cur = strip_parens(&member.object);
                        continue;
                    }
                    return true;
                }
                return saw_call;
            }
            _ => return saw_call,
        }
    }
}

fn is_secret_env_lookup(expr: &Expression<'_>) -> bool {
    let mut cur = strip_parens(expr);
    while let Expression::TSAsExpression(as_expr) = cur {
        cur = strip_parens(&as_expr.expression);
    }
    let prop_upper = match cur.as_member_expression() {
        Some(MemberExpression::StaticMemberExpression(m)) if is_env_root(&m.object) => {
            m.property.name.as_str().to_ascii_uppercase()
        }
        Some(MemberExpression::ComputedMemberExpression(m)) if is_env_root(&m.object) => {
            match strip_parens(&m.expression) {
                Expression::StringLiteral(s) => s.value.as_str().to_ascii_uppercase(),
                _ => return false,
            }
        }
        _ => return false,
    };
    ["SECRET", "TOKEN", "API_KEY", "PASSWORD", "JWT", "AUTH_KEY"]
        .iter()
        .any(|kw| prop_upper.contains(kw))
}

fn is_env_root(expr: &Expression<'_>) -> bool {
    let Expression::StaticMemberExpression(m) = strip_parens(expr) else {
        return false;
    };
    if m.property.name != "env" {
        return false;
    }
    match strip_parens(&m.object) {
        Expression::Identifier(id) => id.name == "process" || id.name == "Bun",
        Expression::MetaProperty(_) => true,
        _ => false,
    }
}

fn is_non_empty_string_expr(expr: &Expression<'_>) -> bool {
    match strip_parens(expr) {
        Expression::StringLiteral(s) => !s.value.trim().is_empty(),
        Expression::TemplateLiteral(t) => {
            t.expressions.is_empty() && t.quasis.iter().any(|q| !q.value.raw.trim().is_empty())
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests;
