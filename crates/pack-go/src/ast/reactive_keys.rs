//! AST checks detecting stale reactive keys in retained Go UI primitives (`DynamicOn`, `For`, `Table`).

use std::collections::BTreeSet;

use tree_sitter::Node;

use super::helpers::node_text;

/// Reports whether a `call_expression` passes a count-only `DynamicOn` key (`return len(...)`)
/// or a partial inline `For`/`Table` key while its render callback reads uncovered fields by value.
pub(super) fn is_stale_reactive_key_call(
    call: Node<'_>,
    field_name: Option<&str>,
    func_text: &str,
    bytes: &[u8],
) -> bool {
    let Some(args_node) = call.child_by_field_name("arguments") else {
        return false;
    };
    let mut cursor = args_node.walk();
    let args: Vec<Node<'_>> = args_node.named_children(&mut cursor).collect();

    let name = field_name.unwrap_or(func_text);
    match name {
        "DynamicOn" => args
            .first()
            .is_some_and(|key_fn| is_count_only_key_fn(*key_fn, bytes)),
        "For" if args.len() >= 3 => {
            is_partial_inline_key_with_uncovered_reads(args[1], args[2], bytes)
        }
        "Table" if args.len() >= 4 => {
            is_partial_inline_key_with_uncovered_reads(args[1], args[3], bytes)
        }
        _ => false,
    }
}

fn is_count_only_key_fn(node: Node<'_>, bytes: &[u8]) -> bool {
    let Some(ret_expr) = single_return_expr(node) else {
        return false;
    };
    if ret_expr.kind() != "call_expression" {
        return false;
    }
    ret_expr
        .child_by_field_name("function")
        .is_some_and(|func| func.kind() == "identifier" && node_text(func, bytes) == "len")
}

fn is_partial_inline_key_with_uncovered_reads(
    key_fn: Node<'_>,
    render_fn: Node<'_>,
    bytes: &[u8],
) -> bool {
    let Some(key_fields) = inline_key_field_set(key_fn, bytes) else {
        return false;
    };
    if render_fn.kind() != "func_literal" {
        return false;
    }
    let Some(render_param) = first_param_name(render_fn, bytes) else {
        return false;
    };
    let Some(body) = render_fn.child_by_field_name("body") else {
        return false;
    };
    let mut aliases = BTreeSet::new();
    aliases.insert(render_param);
    collect_direct_aliases(body, bytes, &mut aliases);
    has_uncovered_field_read(body, bytes, &aliases, &key_fields)
}

fn inline_key_field_set<'src>(key_fn: Node<'_>, bytes: &'src [u8]) -> Option<BTreeSet<&'src str>> {
    if key_fn.kind() != "func_literal" {
        return None;
    }
    let param = first_param_name(key_fn, bytes)?;
    if param.is_empty() {
        return None;
    }
    let ret_expr = single_return_expr(key_fn)?;
    let mut fields = BTreeSet::new();
    if !collect_inline_key_fields(ret_expr, param, bytes, &mut fields) || fields.is_empty() {
        return None;
    }
    Some(fields)
}

fn collect_inline_key_fields<'src>(
    node: Node<'_>,
    param: &str,
    bytes: &'src [u8],
    fields: &mut BTreeSet<&'src str>,
) -> bool {
    if node.kind() == "selector_expression" {
        let is_call_callee = node.parent().is_some_and(|p| {
            p.kind() == "call_expression"
                && p.child_by_field_name("function")
                    .is_some_and(|f| f.id() == node.id())
        });
        if let (Some(operand), Some(field)) = (
            node.child_by_field_name("operand"),
            node.child_by_field_name("field"),
        ) && operand.kind() == "identifier"
            && node_text(operand, bytes) == param
        {
            if is_call_callee {
                return false;
            }
            fields.insert(node_text(field, bytes));
            return true;
        }
    }
    if node.kind() == "identifier"
        && node_text(node, bytes) == param
        && node.parent().is_some_and(|p| p.kind() == "argument_list")
    {
        return false;
    }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if !collect_inline_key_fields(child, param, bytes, fields) {
            return false;
        }
    }
    true
}

fn single_return_expr(func_lit: Node<'_>) -> Option<Node<'_>> {
    if func_lit.kind() != "func_literal" {
        return None;
    }
    let body = func_lit.child_by_field_name("body")?;
    let mut bcur = body.walk();
    let container = body
        .named_children(&mut bcur)
        .find(|n| n.kind() == "statement_list")
        .unwrap_or(body);
    let mut cursor = container.walk();
    let mut stmts = container.named_children(&mut cursor);
    let only_stmt = stmts.next()?;
    if stmts.next().is_some() || only_stmt.kind() != "return_statement" {
        return None;
    }
    let mut rcur = only_stmt.walk();
    let mut exprs = only_stmt
        .named_children(&mut rcur)
        .filter(|n| n.kind() == "expression_list");
    let expr_list = exprs.next()?;
    if expr_list.named_child_count() != 1 {
        return None;
    }
    expr_list.named_child(0)
}

fn first_param_name<'src>(func_lit: Node<'_>, bytes: &'src [u8]) -> Option<&'src str> {
    let params = func_lit.child_by_field_name("parameters")?;
    let first_decl = params.named_child(0)?;
    if first_decl.kind() != "parameter_declaration" {
        return None;
    }
    let name = first_decl.child_by_field_name("name")?;
    if name.kind() != "identifier" {
        return None;
    }
    Some(node_text(name, bytes))
}

fn collect_direct_aliases<'src>(
    node: Node<'_>,
    bytes: &'src [u8],
    aliases: &mut BTreeSet<&'src str>,
) {
    if node.kind() == "short_var_declaration"
        && let (Some(left), Some(right)) = (
            node.child_by_field_name("left"),
            node.child_by_field_name("right"),
        )
        && left.named_child_count() == 1
        && right.named_child_count() == 1
        && let (Some(lhs), Some(rhs)) = (left.named_child(0), right.named_child(0))
        && lhs.kind() == "identifier"
        && rhs.kind() == "identifier"
        && aliases.contains(node_text(rhs, bytes))
    {
        aliases.insert(node_text(lhs, bytes));
    }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        collect_direct_aliases(child, bytes, aliases);
    }
}

fn is_event_registration_call(node: Node<'_>, bytes: &[u8]) -> bool {
    if node.kind() != "call_expression" {
        return false;
    }
    let Some(func) = node.child_by_field_name("function") else {
        return false;
    };
    let method = if func.kind() == "selector_expression" {
        func.child_by_field_name("field")
            .map(|f| node_text(f, bytes))
    } else {
        None
    };
    matches!(
        method,
        Some("OnClick" | "OnDoubleClick" | "OnContextMenu" | "OnSubmit" | "OnChange")
    )
}

fn has_uncovered_field_read(
    node: Node<'_>,
    bytes: &[u8],
    aliases: &BTreeSet<&str>,
    key_fields: &BTreeSet<&str>,
) -> bool {
    if is_event_registration_call(node, bytes) {
        // Still inspect the receiver chain (e.g. `ui.Button(it.Title)`), skip handler closures.
        if let Some(func) = node.child_by_field_name("function")
            && func.kind() == "selector_expression"
            && let Some(operand) = func.child_by_field_name("operand")
        {
            return has_uncovered_field_read(operand, bytes, aliases, key_fields);
        }
        return false;
    }
    if node.kind() == "selector_expression" {
        let is_call_callee = node.parent().is_some_and(|p| {
            p.kind() == "call_expression"
                && p.child_by_field_name("function")
                    .is_some_and(|f| f.id() == node.id())
        });
        if !is_call_callee
            && let (Some(operand), Some(field)) = (
                node.child_by_field_name("operand"),
                node.child_by_field_name("field"),
            )
            && operand.kind() == "identifier"
            && aliases.contains(node_text(operand, bytes))
            && !key_fields.contains(node_text(field, bytes))
        {
            return true;
        }
    }
    let mut cursor = node.walk();
    node.children(&mut cursor)
        .any(|child| has_uncovered_field_read(child, bytes, aliases, key_fields))
}
