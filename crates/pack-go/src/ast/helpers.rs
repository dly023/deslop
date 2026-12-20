//! Pure `tree-sitter-go` AST predicates and parser pool shared by the Go D0 visitor.

use std::cell::RefCell;

use tree_sitter::{Node, Parser, Tree};

thread_local! {
    static GO_PARSER: RefCell<Option<Parser>> = const { RefCell::new(None) };
}

pub(crate) fn parse_go_tree(raw: &str) -> Option<Tree> {
    GO_PARSER.with(|cell| {
        let mut guard = cell.borrow_mut();
        if guard.is_none() {
            let mut parser = Parser::new();
            parser.set_language(&tree_sitter_go::LANGUAGE.into()).ok()?;
            *guard = Some(parser);
        }
        guard.as_mut()?.parse(raw, None)
    })
}

pub(super) fn node_text<'src>(node: Node<'_>, bytes: &'src [u8]) -> &'src str {
    node.utf8_text(bytes).unwrap_or("")
}

pub(super) fn composite_literal_has_field(body: Node<'_>, bytes: &[u8], want: &str) -> bool {
    let mut cursor = body.walk();
    for child in body.named_children(&mut cursor) {
        if child.kind() == "keyed_element"
            && let Some(key) = child.named_child(0)
            && key.utf8_text(bytes).unwrap_or("").trim() == want
        {
            return true;
        }
    }
    false
}

pub(super) fn is_unbounded_http_body_arg(args: Node<'_>, bytes: &[u8]) -> bool {
    let mut cursor = args.walk();
    for arg in args.named_children(&mut cursor) {
        if arg.kind() == "selector_expression"
            && let Some(field) = arg.child_by_field_name("field")
            && field.utf8_text(bytes).unwrap_or("") == "Body"
        {
            return true;
        }
    }
    false
}

pub(super) fn is_errorf_unwrapped_err(args: Node<'_>, bytes: &[u8]) -> bool {
    let mut cursor = args.walk();
    let mut items = args.named_children(&mut cursor);
    let Some(first) = items.next() else {
        return false;
    };
    if !matches!(
        first.kind(),
        "interpreted_string_literal" | "raw_string_literal"
    ) {
        return false;
    }
    let fmt_text = node_text(first, bytes);
    if fmt_text.contains("%w")
        || !(fmt_text.contains("%v")
            || fmt_text.contains("%+v")
            || fmt_text.contains("%#v")
            || fmt_text.contains("%s"))
    {
        return false;
    }
    items.any(|arg| match arg.kind() {
        "identifier" => {
            let name = node_text(arg, bytes);
            name == "err" || (name.len() > 3 && name.ends_with("Err"))
        }
        "call_expression" => arg
            .child_by_field_name("function")
            .is_some_and(|f| node_text(f, bytes).ends_with(".Error")),
        _ => false,
    })
}

pub(super) fn assigned_to_struct_field(call: Node<'_>) -> bool {
    let Some(parent) = call.parent() else {
        return false;
    };
    if matches!(parent.kind(), "keyed_element" | "literal_element") {
        return true;
    }
    if parent.kind() == "expression_list"
        && let Some(assign) = parent.parent()
        && assign.kind() == "assignment_statement"
        && let Some(left) = assign.child_by_field_name("left")
    {
        let mut cursor = left.walk();
        for lhs in left.named_children(&mut cursor) {
            if lhs.kind() == "selector_expression" {
                return true;
            }
        }
    }
    false
}

pub(super) fn returned_directly(call: Node<'_>) -> bool {
    call.parent().is_some_and(|p| {
        p.kind() == "return_statement"
            || (p.kind() == "expression_list"
                && p.parent().is_some_and(|gp| gp.kind() == "return_statement"))
    })
}

pub(super) fn short_decl_var_name(call: Node<'_>, bytes: &[u8]) -> Option<String> {
    let expr_list = call.parent()?;
    if expr_list.kind() != "expression_list" {
        return None;
    }
    let stmt = expr_list.parent()?;
    if !matches!(
        stmt.kind(),
        "short_var_declaration" | "assignment_statement"
    ) {
        return None;
    }
    let left = stmt.child_by_field_name("left")?;
    let first = left.named_child(0)?;
    if first.kind() == "identifier" {
        Some(node_text(first, bytes).to_string())
    } else {
        None
    }
}

pub(super) fn stop_receiver_ident<'src>(func: Node<'_>, bytes: &'src [u8]) -> Option<&'src str> {
    if func.kind() != "selector_expression" {
        return None;
    }
    let operand = func.child_by_field_name("operand")?;
    if operand.kind() == "identifier" {
        Some(node_text(operand, bytes))
    } else {
        None
    }
}

pub(super) fn return_mentions_ident(ret: Node<'_>, bytes: &[u8], name: &str) -> bool {
    if ret.kind() == "identifier" && node_text(ret, bytes) == name {
        return true;
    }
    let mut cursor = ret.walk();
    for child in ret.named_children(&mut cursor) {
        if return_mentions_ident(child, bytes, name) {
            return true;
        }
    }
    false
}

pub(super) fn detect_main_package(root: Node<'_>, bytes: &[u8]) -> bool {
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

pub(super) fn params_look_like_http_handler(node: Node<'_>, bytes: &[u8]) -> bool {
    let Some(params) = node.child_by_field_name("parameters") else {
        return false;
    };
    let text = params.utf8_text(bytes).unwrap_or("");
    text.contains("http.ResponseWriter") || text.contains("*http.Request")
}

pub(super) fn subtree_has_sql_concat(node: Node<'_>, bytes: &[u8]) -> bool {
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

pub(super) fn is_reactive_ui_source(raw: &str, post_funcs: &[String]) -> bool {
    raw.contains("NewSignal")
        || raw.contains("Signal[")
        || raw.contains("/ui\"")
        || raw.contains(".Post(func(")
        || post_funcs.iter().any(|name| raw.contains(name.as_str()))
}

pub(super) fn is_post_ui_call(
    call_node: Node<'_>,
    func_text: &str,
    field_name: Option<&str>,
    post_funcs: &[String],
) -> bool {
    if is_ui_post_ident(func_text, post_funcs)
        || field_name.is_some_and(|f| is_ui_post_ident(f, post_funcs))
    {
        return true;
    }
    field_name == Some("Post")
        && call_node
            .child_by_field_name("arguments")
            .is_some_and(|args| {
                args.named_child_count() == 1
                    && args
                        .named_child(0)
                        .is_some_and(|arg| arg.kind() == "func_literal")
            })
}

fn is_ui_post_ident(name: &str, post_funcs: &[String]) -> bool {
    let bare = name.rsplit('.').next().unwrap_or(name);
    post_funcs.iter().any(|cfg| bare.eq_ignore_ascii_case(cfg))
}

pub(super) fn is_ui_node_return_fn(
    node: Node<'_>,
    bytes: &[u8],
    render_returns: &[String],
) -> bool {
    let Some(result) = node.child_by_field_name("result") else {
        return false;
    };
    let text = node_text(result, bytes);
    render_returns.iter().any(|ty| text.contains(ty.as_str()))
}

pub(super) fn is_signal_mutation_call(field_name: Option<&str>, args: Option<Node<'_>>) -> bool {
    matches!(field_name, Some("Set" | "Update")) && args.is_some_and(|a| a.named_child_count() == 1)
}
