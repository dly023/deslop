//! AST-backed Go D0 rule scanner built on `tree-sitter-go` with transparent lexical fallback.

use std::collections::BTreeSet;

use core_contract::types::Finding;
use core_scanner::walker::ScannedFile;
use tree_sitter::{Node, Parser};

use crate::rules_catalog::build_go_finding;

/// Attempts `tree-sitter-go` AST evaluation on `raw`, returning `None` when parsing fails
/// or reports syntax errors so `scan_source` falls back cleanly to lexical checks.
pub(crate) fn scan_go_ast(
    file: &ScannedFile,
    raw: &str,
    raw_lines: &[&str],
) -> Option<Vec<Finding>> {
    let mut parser = Parser::new();
    parser.set_language(&tree_sitter_go::LANGUAGE.into()).ok()?;
    let tree = parser.parse(raw, None)?;
    let root = tree.root_node();
    if root.has_error() {
        return None;
    }

    let is_main_pkg = detect_main_package(root, raw.as_bytes());
    let mut visitor = GoAstVisitor {
        file,
        bytes: raw.as_bytes(),
        raw_lines,
        pkg_kind: if is_main_pkg {
            PackageKind::Main
        } else {
            PackageKind::Library
        },
        handler_scope: HandlerScope::Outside,
        for_loop_depth: 0,
        pipe_stack: Vec::new(),
        emitted: BTreeSet::new(),
        findings: Vec::new(),
    };
    visitor.visit_node(root);
    visitor
        .findings
        .sort_by_key(|f| (f.line, f.rule_id.clone()));
    Some(visitor.findings)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PackageKind {
    Main,
    Library,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum HandlerScope {
    Outside,
    InHttpHandler,
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum FlagState {
    #[default]
    No,
    Yes,
}

#[derive(Default)]
struct PipeState {
    pipe_line: Option<usize>,
    started: FlagState,
    consumed: FlagState,
}

struct GoAstVisitor<'src> {
    file: &'src ScannedFile,
    bytes: &'src [u8],
    raw_lines: &'src [&'src str],
    pkg_kind: PackageKind,
    handler_scope: HandlerScope,
    for_loop_depth: usize,
    pipe_stack: Vec<PipeState>,
    emitted: BTreeSet<(&'static str, usize)>,
    findings: Vec<Finding>,
}

impl GoAstVisitor<'_> {
    fn emit(&mut self, rule_id: &'static str, node: Node<'_>) {
        let line_no = node.start_position().row + 1;
        self.emit_at_line(rule_id, line_no);
    }

    fn emit_at_line(&mut self, rule_id: &'static str, line_no: usize) {
        if self.emitted.insert((rule_id, line_no)) {
            let snip = self
                .raw_lines
                .get(line_no.saturating_sub(1))
                .copied()
                .unwrap_or("")
                .trim();
            self.findings.push(build_go_finding(
                rule_id,
                &self.file.rel_path,
                line_no,
                snip,
            ));
        }
    }

    fn visit_node(&mut self, node: Node<'_>) {
        match node.kind() {
            "function_declaration" | "method_declaration" => {
                let prev_handler = self.handler_scope;
                let prev_loop = self.for_loop_depth;
                self.handler_scope = if params_look_like_http_handler(node, self.bytes) {
                    HandlerScope::InHttpHandler
                } else {
                    HandlerScope::Outside
                };
                self.for_loop_depth = 0;
                self.pipe_stack.push(PipeState::default());
                self.visit_children(node);
                if let Some(state) = self.pipe_stack.pop() {
                    self.flush_pipe_state(state);
                }
                self.for_loop_depth = prev_loop;
                self.handler_scope = prev_handler;
                return;
            }
            "func_literal" => {
                let prev_handler = self.handler_scope;
                let prev_loop = self.for_loop_depth;
                if params_look_like_http_handler(node, self.bytes) {
                    self.handler_scope = HandlerScope::InHttpHandler;
                }
                self.for_loop_depth = 0;
                self.pipe_stack.push(PipeState::default());
                self.visit_children(node);
                if let Some(state) = self.pipe_stack.pop() {
                    self.flush_pipe_state(state);
                }
                self.for_loop_depth = prev_loop;
                self.handler_scope = prev_handler;
                return;
            }
            "for_statement" => {
                self.for_loop_depth += 1;
                self.visit_children(node);
                self.for_loop_depth -= 1;
                return;
            }
            "defer_statement" => {
                if self.for_loop_depth > 0 {
                    self.emit("GO_DEFER_IN_LOOP", node);
                }
            }
            "assignment_statement" => {
                self.check_assignment(node);
            }
            "selector_expression" => {
                if node_text(node, self.bytes) == "http.DefaultClient" {
                    self.emit("GO_HTTP_DEFAULT_CLIENT", node);
                }
            }
            "call_expression" => {
                self.check_call(node);
            }
            _ => {}
        }
        self.visit_children(node);
    }

    fn visit_children(&mut self, node: Node<'_>) {
        let mut cursor = node.walk();
        for child in node.children(&mut cursor) {
            self.visit_node(child);
        }
    }

    fn flush_pipe_state(&mut self, state: PipeState) {
        if let Some(line_no) = state.pipe_line
            && state.started == FlagState::Yes
            && state.consumed == FlagState::No
        {
            self.emit_at_line("GO_UNREAD_CMD_PIPE", line_no);
        }
    }

    fn check_assignment(&mut self, node: Node<'_>) {
        let Some(op) = node.child_by_field_name("operator") else {
            return;
        };
        if node_text(op, self.bytes) != "=" {
            return;
        }
        let Some(left) = node.child_by_field_name("left") else {
            return;
        };
        let mut cursor = left.walk();
        let mut count = 0usize;
        let mut all_blank = true;
        for lhs_item in left.named_children(&mut cursor) {
            count += 1;
            if lhs_item.kind() != "identifier" || node_text(lhs_item, self.bytes) != "_" {
                all_blank = false;
                break;
            }
        }
        if count > 0 && all_blank {
            self.emit("GO_IGNORED_ERROR", node);
        }
    }

    fn check_call(&mut self, node: Node<'_>) {
        let Some(func) = node.child_by_field_name("function") else {
            return;
        };
        let func_text = node_text(func, self.bytes);

        if func.kind() == "identifier" {
            if self.pkg_kind == PackageKind::Library && func_text == "panic" {
                self.emit("GO_PROD_PANIC", node);
            } else if func_text == "recover"
                && node
                    .parent()
                    .is_some_and(|p| p.kind() == "expression_statement")
            {
                self.emit("GO_SILENT_RECOVER", node);
            }
        }

        if self.handler_scope == HandlerScope::InHttpHandler && func_text == "context.Background" {
            self.emit("GO_BG_CONTEXT_IN_HANDLER", node);
        }

        if matches!(func_text, "http.Get" | "http.Post" | "http.Head") {
            self.emit("GO_HTTP_DEFAULT_CLIENT", node);
        }

        let field_name = if func.kind() == "selector_expression" {
            func.child_by_field_name("field")
                .map(|f| node_text(f, self.bytes))
        } else {
            None
        };

        if let Some(field) = field_name
            && matches!(
                field,
                "Query" | "QueryRow" | "Exec" | "QueryContext" | "QueryRowContext" | "ExecContext"
            )
            && node
                .child_by_field_name("arguments")
                .is_some_and(|args| subtree_has_sql_concat(args, self.bytes))
        {
            self.emit("GO_SQL_STRING_CONCAT", node);
        }

        let call_line = node.start_position().row + 1;
        if let Some(state) = self.pipe_stack.last_mut() {
            if matches!(field_name, Some("StdoutPipe" | "StderrPipe")) && state.pipe_line.is_none()
            {
                state.pipe_line = Some(call_line);
            }
            if field_name == Some("Start") {
                state.started = FlagState::Yes;
            }
            if matches!(func_text, "io.ReadAll" | "io.Copy" | "bufio.NewScanner")
                || matches!(field_name, Some("Read" | "Output" | "CombinedOutput"))
            {
                state.consumed = FlagState::Yes;
            }
        }
    }
}

fn node_text<'src>(node: Node<'_>, bytes: &'src [u8]) -> &'src str {
    node.utf8_text(bytes).unwrap_or("")
}

fn detect_main_package(root: Node<'_>, bytes: &[u8]) -> bool {
    let mut cursor = root.walk();
    for child in root.named_children(&mut cursor) {
        if child.kind() == "package_clause" {
            let mut pc = child.walk();
            for item in child.named_children(&mut pc) {
                if item.kind() == "package_identifier" {
                    return item.utf8_text(bytes).unwrap_or("") == "main";
                }
            }
        }
    }
    false
}

fn params_look_like_http_handler(node: Node<'_>, bytes: &[u8]) -> bool {
    let Some(params) = node.child_by_field_name("parameters") else {
        return false;
    };
    let text = params.utf8_text(bytes).unwrap_or("");
    text.contains("http.ResponseWriter") || text.contains("*http.Request")
}

fn subtree_has_sql_concat(node: Node<'_>, bytes: &[u8]) -> bool {
    match node.kind() {
        "call_expression" => {
            if let Some(func) = node.child_by_field_name("function")
                && func.utf8_text(bytes).unwrap_or("") == "fmt.Sprintf"
            {
                return true;
            }
        }
        "binary_expression" => {
            if let Some(op) = node.child_by_field_name("operator")
                && op.utf8_text(bytes).unwrap_or("") == "+"
            {
                return true;
            }
        }
        "func_literal" => return false,
        _ => {}
    }
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        if subtree_has_sql_concat(child, bytes) {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests;
