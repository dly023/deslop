//! AST-backed Go D0 rule scanner built on `tree-sitter-go` with transparent lexical fallback.

pub(crate) mod helpers;
mod reactive_keys;

use std::collections::BTreeSet;

use core_contract::types::{Finding, RepoConfig};
use core_scanner::walker::ScannedFile;
use tree_sitter::Node;

use self::helpers::{
    assigned_to_struct_field, composite_literal_has_field, detect_main_package,
    is_errorf_unwrapped_err, is_post_ui_call, is_reactive_ui_source, is_signal_mutation_call,
    is_ui_node_return_fn, is_unbounded_http_body_arg, node_text, params_look_like_http_handler,
    parse_go_tree, return_mentions_ident, returned_directly, short_decl_var_name,
    stop_receiver_ident, subtree_has_sql_concat,
};
use crate::rules_catalog::build_go_finding;

/// Attempts `tree-sitter-go` AST evaluation on `raw`, returning `None` when parsing fails
/// or reports syntax errors so `scan_source` falls back cleanly to lexical checks.
pub(crate) fn scan_go_ast(
    file: &ScannedFile,
    raw: &str,
    raw_lines: &[&str],
    config: &RepoConfig,
) -> Option<Vec<Finding>> {
    let tree = parse_go_tree(raw)?;
    let root = tree.root_node();
    if root.has_error() {
        return None;
    }

    let is_main_pkg = detect_main_package(root, raw.as_bytes());
    let mut visitor = GoAstVisitor {
        file,
        bytes: raw.as_bytes(),
        raw_lines,
        config,
        pkg_kind: if is_main_pkg {
            PackageKind::Main
        } else {
            PackageKind::Library
        },
        ui_reactive: is_reactive_ui_source(raw, &config.go_ui_post_funcs),
        goroutine_depth: 0,
        post_ui_depth: 0,
        fn_stack: vec![FnScopeState::default()],
        emitted: BTreeSet::new(),
        findings: Vec::new(),
    };
    visitor.visit_node(root);
    if let Some(top) = visitor.fn_stack.pop() {
        visitor.flush_fn_state(top);
    }
    visitor
        .findings
        .sort_by(|a, b| a.line.cmp(&b.line).then_with(|| a.rule_id.cmp(&b.rule_id)));
    Some(visitor.findings)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PackageKind {
    Main,
    Library,
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum HandlerScope {
    #[default]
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

struct TrackedTicker {
    line: usize,
    var_name: Option<String>,
    stopped: FlagState,
    returned: FlagState,
}

#[derive(Default)]
struct FnScopeState {
    handler_scope: HandlerScope,
    in_ui_render_fn: bool,
    for_loop_depth: usize,
    saw_max_bytes_reader: FlagState,
    unbounded_http_read_lines: Vec<usize>,
    pipe: PipeState,
    tickers: Vec<TrackedTicker>,
}

struct GoAstVisitor<'src> {
    file: &'src ScannedFile,
    bytes: &'src [u8],
    raw_lines: &'src [&'src str],
    config: &'src RepoConfig,
    pkg_kind: PackageKind,
    ui_reactive: bool,
    goroutine_depth: usize,
    post_ui_depth: usize,
    fn_stack: Vec<FnScopeState>,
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

    fn current_fn(&mut self) -> Option<&mut FnScopeState> {
        self.fn_stack.last_mut()
    }

    fn visit_node(&mut self, node: Node<'_>) {
        match node.kind() {
            "function_declaration" | "method_declaration" => {
                let handler_scope = if params_look_like_http_handler(node, self.bytes) {
                    HandlerScope::InHttpHandler
                } else {
                    HandlerScope::Outside
                };
                let in_ui_render_fn = self.ui_reactive
                    && is_ui_node_return_fn(node, self.bytes, &self.config.go_ui_render_returns);
                self.fn_stack.push(FnScopeState {
                    handler_scope,
                    in_ui_render_fn,
                    ..FnScopeState::default()
                });
                self.visit_children(node);
                if let Some(state) = self.fn_stack.pop() {
                    self.flush_fn_state(state);
                }
                return;
            }
            "func_literal" => {
                let inherited = self
                    .fn_stack
                    .last()
                    .map_or(HandlerScope::Outside, |f| f.handler_scope);
                let handler_scope = if params_look_like_http_handler(node, self.bytes) {
                    HandlerScope::InHttpHandler
                } else {
                    inherited
                };
                self.fn_stack.push(FnScopeState {
                    handler_scope,
                    in_ui_render_fn: false,
                    ..FnScopeState::default()
                });
                self.visit_children(node);
                if let Some(state) = self.fn_stack.pop() {
                    self.flush_fn_state(state);
                }
                return;
            }
            "return_statement" => {
                if let Some(frame) = self.fn_stack.last_mut() {
                    for ticker in &mut frame.tickers {
                        if let Some(ref var) = ticker.var_name
                            && return_mentions_ident(node, self.bytes, var)
                        {
                            ticker.returned = FlagState::Yes;
                        }
                    }
                }
            }
            "for_statement" => {
                if let Some(frame) = self.current_fn() {
                    frame.for_loop_depth += 1;
                }
                self.visit_children(node);
                if let Some(frame) = self.current_fn() {
                    frame.for_loop_depth = frame.for_loop_depth.saturating_sub(1);
                }
                return;
            }
            "go_statement" => {
                self.goroutine_depth += 1;
                self.visit_children(node);
                self.goroutine_depth = self.goroutine_depth.saturating_sub(1);
                return;
            }
            "defer_statement" => {
                if self.fn_stack.last().is_some_and(|f| f.for_loop_depth > 0) {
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
                if self.check_call(node) {
                    return;
                }
            }
            "composite_literal" => {
                self.check_composite_literal(node);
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

    fn flush_fn_state(&mut self, state: FnScopeState) {
        if let Some(line_no) = state.pipe.pipe_line
            && state.pipe.started == FlagState::Yes
            && state.pipe.consumed == FlagState::No
        {
            self.emit_at_line("GO_UNREAD_CMD_PIPE", line_no);
        }
        for ticker in state.tickers {
            if ticker.stopped == FlagState::No && ticker.returned == FlagState::No {
                self.emit_at_line("GO_TICKER_NO_STOP", ticker.line);
            }
        }
        if state.saw_max_bytes_reader == FlagState::No {
            for line_no in state.unbounded_http_read_lines {
                self.emit_at_line("GO_UNBOUNDED_HTTP_READ", line_no);
            }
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

    fn check_call(&mut self, node: Node<'_>) -> bool {
        let Some(func) = node.child_by_field_name("function") else {
            return false;
        };
        let func_text = node_text(func, self.bytes);
        let in_http_handler = self
            .fn_stack
            .last()
            .is_some_and(|f| f.handler_scope == HandlerScope::InHttpHandler);
        let in_for_loop = self.fn_stack.last().is_some_and(|f| f.for_loop_depth > 0);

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

        if in_http_handler && func_text == "context.Background" {
            self.emit("GO_BG_CONTEXT_IN_HANDLER", node);
        }

        if matches!(func_text, "http.Get" | "http.Post" | "http.Head") {
            self.emit("GO_HTTP_DEFAULT_CLIENT", node);
        }

        if func_text == "exec.Command" {
            self.emit("GO_UNBOUNDED_EXEC_COMMAND", node);
        }

        if in_for_loop && func_text == "time.After" {
            self.emit("GO_TIME_AFTER_IN_LOOP", node);
        }

        if self.pkg_kind == PackageKind::Library
            && matches!(
                func_text,
                "os.Exit" | "log.Fatal" | "log.Fatalf" | "log.Fatalln"
            )
        {
            self.emit("GO_OS_EXIT_IN_LIB", node);
        }

        if func_text == "fmt.Errorf"
            && node
                .child_by_field_name("arguments")
                .is_some_and(|args| is_errorf_unwrapped_err(args, self.bytes))
        {
            self.emit("GO_ERRORF_NO_WRAP", node);
        }

        let call_line = node.start_position().row + 1;
        if func_text == "http.MaxBytesReader"
            && let Some(frame) = self.current_fn()
        {
            frame.saw_max_bytes_reader = FlagState::Yes;
        }
        if func_text == "io.ReadAll"
            && node
                .child_by_field_name("arguments")
                .is_some_and(|args| is_unbounded_http_body_arg(args, self.bytes))
            && let Some(frame) = self.current_fn()
        {
            frame.unbounded_http_read_lines.push(call_line);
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

        if self.ui_reactive
            && reactive_keys::is_stale_reactive_key_call(node, field_name, func_text, self.bytes)
        {
            self.emit("GO_UI_STALE_REACTIVE_KEY", node);
        }

        if self.ui_reactive
            && is_signal_mutation_call(field_name, node.child_by_field_name("arguments"))
        {
            if self.goroutine_depth > 0 && self.post_ui_depth == 0 {
                self.emit("GO_BG_UI_MUTATION", node);
            } else if self.fn_stack.last().is_some_and(|f| f.in_ui_render_fn)
                && self.post_ui_depth == 0
            {
                self.emit("GO_VIEW_RENDER_SIGNAL_WRITE", node);
            }
        }

        self.track_pipe_call(func_text, field_name, call_line);
        self.track_ticker_call(node, func, func_text, field_name, call_line);

        if is_post_ui_call(node, func_text, field_name, &self.config.go_ui_post_funcs) {
            self.post_ui_depth += 1;
            self.visit_children(node);
            self.post_ui_depth = self.post_ui_depth.saturating_sub(1);
            return true;
        }
        false
    }

    fn track_pipe_call(&mut self, func_text: &str, field_name: Option<&str>, call_line: usize) {
        if let Some(frame) = self.current_fn() {
            if matches!(field_name, Some("StdoutPipe" | "StderrPipe"))
                && frame.pipe.pipe_line.is_none()
            {
                frame.pipe.pipe_line = Some(call_line);
            }
            if field_name == Some("Start") {
                frame.pipe.started = FlagState::Yes;
            }
        }
        if matches!(func_text, "io.ReadAll" | "io.Copy" | "bufio.NewScanner")
            || matches!(field_name, Some("Read" | "Output" | "CombinedOutput"))
        {
            for frame in self.fn_stack.iter_mut().rev() {
                frame.pipe.consumed = FlagState::Yes;
            }
        }
    }

    fn track_ticker_call(
        &mut self,
        node: Node<'_>,
        func: Node<'_>,
        func_text: &str,
        field_name: Option<&str>,
        call_line: usize,
    ) {
        if func_text == "time.NewTicker"
            && !assigned_to_struct_field(node)
            && !returned_directly(node)
            && !node
                .parent()
                .is_some_and(|p| p.kind() == "selector_expression")
        {
            let var_name = short_decl_var_name(node, self.bytes);
            if let Some(frame) = self.current_fn() {
                frame.tickers.push(TrackedTicker {
                    line: call_line,
                    var_name,
                    stopped: FlagState::No,
                    returned: FlagState::No,
                });
            }
        }
        if field_name == Some("Stop")
            && let Some(recv_name) = stop_receiver_ident(func, self.bytes)
        {
            for frame in self.fn_stack.iter_mut().rev() {
                if let Some(ticker) = frame
                    .tickers
                    .iter_mut()
                    .rev()
                    .find(|t| t.var_name.as_deref() == Some(recv_name))
                {
                    ticker.stopped = FlagState::Yes;
                    break;
                }
            }
        }
    }

    fn check_composite_literal(&mut self, node: Node<'_>) {
        let Some(ty) = node.child_by_field_name("type") else {
            return;
        };
        if node_text(ty, self.bytes) != "http.Client" {
            return;
        }
        let Some(body) = node.child_by_field_name("body") else {
            self.emit("GO_HTTP_CLIENT_NO_TIMEOUT", node);
            return;
        };
        if !composite_literal_has_field(body, self.bytes, "Timeout") {
            self.emit("GO_HTTP_CLIENT_NO_TIMEOUT", node);
        }
    }
}

#[cfg(test)]
mod tests;
