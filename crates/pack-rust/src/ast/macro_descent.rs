//! Best-effort, bounded-depth AST descent into common Rust container macros (`cfg_if!`, `select!`, `join!`)
//! without invoking `cargo expand` or external compiler passes.

use syn::parse::{ParseStream, Parser};
use syn::punctuated::Punctuated;
use syn::visit::{self, Visit};
use syn::{Attribute, Block, Expr, File, Ident, Item, Macro, Pat, Stmt, Token, braced};

pub(crate) const MAX_MACRO_DEPTH: u8 = 4;

pub(crate) enum ParsedMacroBody {
    File(File),
    Stmts(Vec<Stmt>),
    Exprs(Vec<Expr>),
}

/// Returns true for `macro_rules!` definitions whose template bodies must not be scanned as expanded code.
#[must_use]
pub(crate) fn is_macro_definition(mac: &Macro) -> bool {
    mac.path.is_ident("macro_rules")
}

/// Dispatches a parsed macro body through any AST visitor implementing `for<'ast> Visit<'ast>`.
pub(crate) fn visit_parsed_macro_body<V>(visitor: &mut V, body: &ParsedMacroBody)
where
    V: for<'ast> Visit<'ast>,
{
    match body {
        ParsedMacroBody::File(file) => visitor.visit_file(file),
        ParsedMacroBody::Stmts(stmts) => {
            for stmt in stmts {
                visitor.visit_stmt(stmt);
            }
        }
        ParsedMacroBody::Exprs(exprs) => {
            for expr in exprs {
                visitor.visit_expr(expr);
            }
        }
    }
}

/// Best-effort parse of macro arguments into structured AST nodes while preserving original spans.
pub(crate) fn parse_macro_body(mac: &Macro) -> Option<ParsedMacroBody> {
    if is_macro_definition(mac) || mac.tokens.is_empty() {
        return None;
    }
    let last_ident = mac
        .path
        .segments
        .last()
        .map(|seg| seg.ident.to_string())
        .unwrap_or_default();

    if last_ident == "cfg_if"
        && let Ok(file) = parse_cfg_if.parse2(mac.tokens.clone())
    {
        return Some(ParsedMacroBody::File(file));
    }
    if last_ident == "select"
        && let Ok(exprs) = parse_select_arms.parse2(mac.tokens.clone())
    {
        return Some(ParsedMacroBody::Exprs(exprs));
    }

    if let Ok(file) = syn::parse2::<File>(mac.tokens.clone())
        && !file.items.is_empty()
    {
        return Some(ParsedMacroBody::File(file));
    }
    if let Ok(stmts) = Block::parse_within.parse2(mac.tokens.clone()) {
        return Some(ParsedMacroBody::Stmts(stmts));
    }
    if let Ok(exprs) = Punctuated::<Expr, Token![,]>::parse_terminated.parse2(mac.tokens.clone())
        && !exprs.is_empty()
    {
        return Some(ParsedMacroBody::Exprs(exprs.into_iter().collect()));
    }
    None
}

fn parse_cfg_if(input: ParseStream<'_>) -> syn::Result<File> {
    let mut all_items = Vec::new();
    let mut expect_if = true;

    while !input.is_empty() {
        if expect_if {
            input.parse::<Token![if]>()?;
            let attrs = input.call(Attribute::parse_outer)?;
            let content;
            braced!(content in input);
            while !content.is_empty() {
                let mut item: Item = content.parse()?;
                prepend_item_attrs(&mut item, &attrs);
                all_items.push(item);
            }
            if input.peek(Token![else]) {
                input.parse::<Token![else]>()?;
                expect_if = input.peek(Token![if]);
            } else {
                break;
            }
        } else {
            let content;
            braced!(content in input);
            while !content.is_empty() {
                all_items.push(content.parse::<Item>()?);
            }
            break;
        }
    }
    if !input.is_empty() {
        return Err(input.error("unexpected trailing tokens in cfg_if!"));
    }

    Ok(File {
        shebang: None,
        frontmatter: None,
        attrs: Vec::new(),
        items: all_items,
    })
}

fn prepend_item_attrs(item: &mut Item, branch_attrs: &[Attribute]) {
    let target = match item {
        Item::Const(i) => &mut i.attrs,
        Item::Enum(i) => &mut i.attrs,
        Item::ExternCrate(i) => &mut i.attrs,
        Item::Fn(i) => &mut i.attrs,
        Item::ForeignMod(i) => &mut i.attrs,
        Item::Impl(i) => &mut i.attrs,
        Item::Macro(i) => &mut i.attrs,
        Item::Mod(i) => &mut i.attrs,
        Item::Static(i) => &mut i.attrs,
        Item::Struct(i) => &mut i.attrs,
        Item::Trait(i) => &mut i.attrs,
        Item::TraitAlias(i) => &mut i.attrs,
        Item::Type(i) => &mut i.attrs,
        Item::Union(i) => &mut i.attrs,
        Item::Use(i) => &mut i.attrs,
        _ => return,
    };
    let mut combined = branch_attrs.to_vec();
    combined.append(target);
    *target = combined;
}

fn parse_select_arms(input: ParseStream<'_>) -> syn::Result<Vec<Expr>> {
    if input.peek(Ident) && input.peek2(Token![;]) {
        let kw: Ident = input.parse()?;
        if kw != "biased" {
            return Err(syn::Error::new(kw.span(), "expected `biased`"));
        }
        input.parse::<Token![;]>()?;
    }

    let mut exprs = Vec::new();
    while !input.is_empty() {
        if input.peek(Token![else]) {
            input.parse::<Token![else]>()?;
            input.parse::<Token![=>]>()?;
            exprs.push(parse_select_handler(input)?);
        } else {
            Pat::parse_multi_with_leading_vert(input)?;
            input.parse::<Token![=]>()?;
            exprs.push(input.parse::<Expr>()?);
            if input.peek(Token![,]) {
                input.parse::<Token![,]>()?;
                input.parse::<Token![if]>()?;
                exprs.push(input.parse::<Expr>()?);
            }
            input.parse::<Token![=>]>()?;
            exprs.push(parse_select_handler(input)?);
        }
        while input.peek(Token![,]) || input.peek(Token![;]) {
            if input.peek(Token![,]) {
                input.parse::<Token![,]>()?;
            } else {
                input.parse::<Token![;]>()?;
            }
        }
    }
    Ok(exprs)
}

fn parse_select_handler(input: ParseStream<'_>) -> syn::Result<Expr> {
    if input.peek(syn::token::Brace) {
        let block: Block = input.parse()?;
        Ok(Expr::Block(syn::ExprBlock {
            attrs: Vec::new(),
            label: None,
            block,
        }))
    } else {
        input.parse::<Expr>()
    }
}

/// Convenience wrapper verifying whether an `ItemMacro` should be treated as a definition (`macro_rules!`).
pub(crate) fn visit_item_macro_body<'ast, V: Visit<'ast>>(
    visitor: &mut V,
    node: &'ast syn::ItemMacro,
) {
    if node.ident.is_none() {
        visit::visit_item_macro(visitor, node);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn first_macro(src: &str) -> Macro {
        let file = syn::parse_file(src).unwrap();
        let mac = match file.items.into_iter().next() {
            Some(Item::Macro(m)) => Some(m.mac),
            Some(Item::Fn(f)) => match f.block.stmts.into_iter().next() {
                Some(Stmt::Macro(m)) => Some(m.mac),
                Some(Stmt::Expr(Expr::Macro(m), _)) => Some(m.mac),
                _ => None,
            },
            _ => None,
        };
        mac.unwrap()
    }

    struct DepthCheckVisitor {
        macro_depth: u8,
        calls: usize,
    }

    impl<'ast> Visit<'ast> for DepthCheckVisitor {
        fn visit_expr_call(&mut self, node: &'ast syn::ExprCall) {
            self.calls += 1;
            visit::visit_expr_call(self, node);
        }

        fn visit_macro(&mut self, mac: &'ast Macro) {
            if self.macro_depth >= MAX_MACRO_DEPTH {
                return;
            }
            if let Some(body) = parse_macro_body(mac) {
                self.macro_depth += 1;
                visit_parsed_macro_body(self, &body);
                self.macro_depth -= 1;
            }
        }
    }

    #[test]
    fn parses_cfg_if_select_join_and_skips_macro_rules_or_dsl() {
        let cfg_mac = first_macro(
            "cfg_if::cfg_if! {\n    if #[cfg(unix)] { pub fn u() {} } else if #[cfg(test)] { pub fn t() {} } else { pub fn e() {} }\n}\n",
        );
        let items = match parse_macro_body(&cfg_mac) {
            Some(ParsedMacroBody::File(f)) => f.items,
            _ => Vec::new(),
        };
        assert_eq!(items.len(), 3);
        assert!(matches!(&items[1], Item::Fn(fun) if !fun.attrs.is_empty()));

        let cfg_all = first_macro(
            "cfg_if::cfg_if! { if #[cfg(test)] { const C: i32 = 1; enum E { A } extern crate core; extern \"C\" {} fn f() {} impl S {} m!(); mod sub {} static ST: i32 = 1; struct S; trait T {} trait TA = Send; type Ty = i32; union U { a: i32 } use std::fmt; } }\n",
        );
        let cfg_all_items = match parse_macro_body(&cfg_all) {
            Some(ParsedMacroBody::File(f)) => f.items,
            _ => Vec::new(),
        };
        assert_eq!(cfg_all_items.len(), 15);
        assert!(
            cfg_all_items
                .iter()
                .all(|it| !crate::ast::regions::item_attrs(it).is_empty())
        );

        let select_mac = first_macro(
            "async fn g() {\n    tokio::select! {\n        biased;\n        x = recv(), if ready => handle(x),\n        _ = ping() => { work(); },\n        else => fallback(),\n    }\n}\n",
        );
        let select_len = match parse_macro_body(&select_mac) {
            Some(ParsedMacroBody::Exprs(exprs)) => exprs.len(),
            _ => 0,
        };
        assert_eq!(select_len, 6);

        let select_no_biased = first_macro(
            "async fn g() {\n    tokio::select! {\n        a = foo() => if ok { bar() } else { baz() },\n    }\n}\n",
        );
        assert!(matches!(
            parse_macro_body(&select_no_biased),
            Some(ParsedMacroBody::Exprs(v)) if v.len() == 2
        ));

        let stmts_mac = first_macro("fn g() { wrap!(let x = 1; use_x(x);); }\n");
        assert!(matches!(
            parse_macro_body(&stmts_mac),
            Some(ParsedMacroBody::Stmts(v)) if v.len() == 2
        ));

        let empty_mac = first_macro("empty!();\n");
        assert!(parse_macro_body(&empty_mac).is_none());

        let inner_attr_only = first_macro("attr_only!(#![allow(dead_code)]);\n");
        assert!(parse_macro_body(&inner_attr_only).is_none());

        let join_mac =
            first_macro("async fn g() {\n    tokio::join!(a(), std::fs::read(\"x\"));\n}\n");
        let join_len = match parse_macro_body(&join_mac) {
            Some(ParsedMacroBody::Exprs(exprs)) => exprs.len(),
            _ => 0,
        };
        assert_eq!(join_len, 2);

        let def_mac = first_macro("macro_rules! helper { () => { 1 + 1 } }\n");
        assert!(is_macro_definition(&def_mac));
        assert!(parse_macro_body(&def_mac).is_none());

        let dsl_mac = first_macro("html!(<div class=1 => />);");
        assert!(parse_macro_body(&dsl_mac).is_none());

        let deep = syn::parse_file("m1!(m2!(m3!(m4!(m5!(leaf_beyond_limit())))));\n").unwrap();
        let mut depth_vis = DepthCheckVisitor {
            macro_depth: 0,
            calls: 0,
        };
        depth_vis.visit_file(&deep);
        assert_eq!(depth_vis.calls, 0);

        let within = syn::parse_file("m1!(m2!(leaf_ok()));\n").unwrap();
        depth_vis.visit_file(&within);
        assert_eq!(depth_vis.calls, 1);
    }
}
