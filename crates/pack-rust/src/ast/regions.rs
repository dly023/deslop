//! AST-guided test, async, and `Drop` region detection backed by `syn` v3 with lexical fallback.

use proc_macro2::Span;
use syn::meta::ParseNestedMeta;
use syn::spanned::Spanned;
use syn::visit::{self, Visit};
use syn::{
    Attribute, Expr, ExprAsync, ExprClosure, File, ImplItemFn, Item, ItemFn, ItemImpl, ItemMod,
    Token, TraitItemFn,
};

use crate::strip::{StrippedLine, strip_rust_file};

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct LineFlags {
    pub(crate) in_test: bool,
    pub(crate) in_async_fn: bool,
    pub(crate) in_drop_impl: bool,
}

#[derive(Debug, Clone, Copy)]
enum RegionKind {
    Test,
    Async,
    DropImpl,
}

/// Reuses an optional pre-parsed `syn::File` to override `in_test`, `in_async_fn`,
/// and `in_drop_impl` on `strip_rust_file` output, falling back lexically if `None`.
#[must_use]
pub(crate) fn strip_rust_with_parsed_ast(raw: &str, parsed: Option<&File>) -> Vec<StrippedLine> {
    let mut stripped = strip_rust_file(raw);
    let Some(file) = parsed else {
        return stripped;
    };
    let flags = compute_ast_line_flags(file, stripped.len());
    for (line, flag) in stripped.iter_mut().zip(flags) {
        line.in_test = flag.in_test;
        line.in_async_fn = flag.in_async_fn;
        line.in_drop_impl = flag.in_drop_impl;
    }
    stripped
}

/// Computes per-line region flags (`0`-indexed matching `raw.lines()`) from a parsed `syn::File`.
#[must_use]
pub(crate) fn compute_ast_line_flags(file: &File, line_count: usize) -> Vec<LineFlags> {
    let mut visitor = RegionVisitor {
        flags: vec![LineFlags::default(); line_count],
    };
    visitor.visit_file(file);
    visitor.flags
}

/// Returns true if attributes mark a test item (`#[test]`, `#[*::test]`, or `#[cfg(..test..)]` outside `not(...)`).
#[must_use]
pub(crate) fn has_test_attr(attrs: &[Attribute]) -> bool {
    attrs.iter().any(is_test_attribute)
}

fn is_test_attribute(attr: &Attribute) -> bool {
    let path = attr.path();
    if path.is_ident("test") || path.segments.last().is_some_and(|seg| seg.ident == "test") {
        return true;
    }
    if path.is_ident("cfg") {
        let mut found = false;
        if attr
            .parse_nested_meta(|meta| scan_cfg_meta(meta, &mut found))
            .is_ok()
        {
            return found;
        }
    }
    false
}

fn scan_cfg_meta(meta: ParseNestedMeta<'_>, found: &mut bool) -> syn::Result<()> {
    if meta.path.is_ident("test")
        && !meta.input.peek(Token![=])
        && !meta.input.peek(syn::token::Paren)
    {
        *found = true;
        return Ok(());
    }
    if meta.path.is_ident("not") {
        if meta.input.peek(syn::token::Paren) {
            meta.parse_nested_meta(consume_cfg_nested)?;
        }
        return Ok(());
    }
    if (meta.path.is_ident("all") || meta.path.is_ident("any"))
        && meta.input.peek(syn::token::Paren)
    {
        return meta.parse_nested_meta(|nested| scan_cfg_meta(nested, found));
    }
    consume_cfg_nested(meta)
}

fn consume_cfg_nested(meta: ParseNestedMeta<'_>) -> syn::Result<()> {
    if meta.input.peek(Token![=]) {
        let _expr: Expr = meta.value()?.parse()?;
    } else if meta.input.peek(syn::token::Paren) {
        meta.parse_nested_meta(consume_cfg_nested)?;
    }
    Ok(())
}

struct RegionVisitor {
    flags: Vec<LineFlags>,
}

impl RegionVisitor {
    fn mark_span(&mut self, span: Span, kind: RegionKind) {
        let start = span.start().line;
        if start == 0 || self.flags.is_empty() {
            return;
        }
        let max_idx = self.flags.len().saturating_sub(1);
        let lo = start.saturating_sub(1).min(max_idx);
        let hi = span.end().line.saturating_sub(1).clamp(lo, max_idx);
        for flag in &mut self.flags[lo..=hi] {
            match kind {
                RegionKind::Test => flag.in_test = true,
                RegionKind::Async => flag.in_async_fn = true,
                RegionKind::DropImpl => flag.in_drop_impl = true,
            }
        }
    }
}

impl<'ast> Visit<'ast> for RegionVisitor {
    fn visit_file(&mut self, file: &'ast File) {
        if has_test_attr(&file.attrs) {
            for flag in &mut self.flags {
                flag.in_test = true;
            }
        }
        visit::visit_file(self, file);
    }

    fn visit_item(&mut self, item: &'ast Item) {
        if has_test_attr(item_attrs(item)) {
            self.mark_span(item.span(), RegionKind::Test);
        }
        visit::visit_item(self, item);
    }

    fn visit_item_mod(&mut self, node: &'ast ItemMod) {
        if has_test_attr(&node.attrs) {
            self.mark_span(node.span(), RegionKind::Test);
        }
        visit::visit_item_mod(self, node);
    }

    fn visit_item_fn(&mut self, node: &'ast ItemFn) {
        if has_test_attr(&node.attrs) {
            self.mark_span(node.span(), RegionKind::Test);
        }
        if node.sig.asyncness.is_some() {
            self.mark_span(node.span(), RegionKind::Async);
        }
        visit::visit_item_fn(self, node);
    }

    fn visit_impl_item_fn(&mut self, node: &'ast ImplItemFn) {
        if has_test_attr(&node.attrs) {
            self.mark_span(node.span(), RegionKind::Test);
        }
        if node.sig.asyncness.is_some() {
            self.mark_span(node.span(), RegionKind::Async);
        }
        visit::visit_impl_item_fn(self, node);
    }

    fn visit_trait_item_fn(&mut self, node: &'ast TraitItemFn) {
        if has_test_attr(&node.attrs) {
            self.mark_span(node.span(), RegionKind::Test);
        }
        if node.default.is_some() && node.sig.asyncness.is_some() {
            self.mark_span(node.span(), RegionKind::Async);
        }
        visit::visit_trait_item_fn(self, node);
    }

    fn visit_expr_async(&mut self, node: &'ast ExprAsync) {
        self.mark_span(node.span(), RegionKind::Async);
        visit::visit_expr_async(self, node);
    }

    fn visit_expr_closure(&mut self, node: &'ast ExprClosure) {
        if node.asyncness.is_some() {
            self.mark_span(node.span(), RegionKind::Async);
        }
        visit::visit_expr_closure(self, node);
    }

    fn visit_item_impl(&mut self, node: &'ast ItemImpl) {
        if has_test_attr(&node.attrs) {
            self.mark_span(node.span(), RegionKind::Test);
        }
        if let Some((trait_path, _)) = &node.trait_
            && trait_path
                .segments
                .last()
                .is_some_and(|seg| seg.ident == "Drop")
        {
            self.mark_span(node.span(), RegionKind::DropImpl);
        }
        visit::visit_item_impl(self, node);
    }
}

pub(crate) fn item_attrs(item: &Item) -> &[Attribute] {
    match item {
        Item::Const(i) => &i.attrs,
        Item::Enum(i) => &i.attrs,
        Item::ExternCrate(i) => &i.attrs,
        Item::Fn(i) => &i.attrs,
        Item::ForeignMod(i) => &i.attrs,
        Item::Impl(i) => &i.attrs,
        Item::Macro(i) => &i.attrs,
        Item::Mod(i) => &i.attrs,
        Item::Static(i) => &i.attrs,
        Item::Struct(i) => &i.attrs,
        Item::Trait(i) => &i.attrs,
        Item::TraitAlias(i) => &i.attrs,
        Item::Type(i) => &i.attrs,
        Item::Union(i) => &i.attrs,
        Item::Use(i) => &i.attrs,
        _ => &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strip_with_ast(src: &str) -> Vec<StrippedLine> {
        let parsed = syn::parse_file(src).ok();
        strip_rust_with_parsed_ast(src, parsed.as_ref())
    }

    #[test]
    fn ast_regions_handle_cfg_not_test_and_custom_test_attrs() {
        let src = "\
#[cfg(not(test))]
fn prod_helper() { let x = 1; }

#[tokio::test]
async fn async_test_case() { let y = 2; }

#[cfg(all(test, unix))]
fn unix_test_only() { let z = 3; }

fn spawn_task() {
    let _f = async {
        let inner = 4;
        inner
    };
}

impl std::ops::Drop for Guard {
    fn drop(&mut self) {
        let cleanup = 5;
    }
}
";
        let stripped = strip_with_ast(src);
        assert!(!stripped[1].in_test, "cfg(not(test)) must remain prod");
        assert!(stripped[4].in_test, "#[tokio::test] must be marked in_test");
        assert!(
            stripped[7].in_test,
            "#[cfg(all(test, unix))] must be in_test"
        );
        assert!(
            !stripped[10].in_test && stripped[11].in_async_fn && !stripped[9].in_async_fn,
            "async block inside sync fn must set in_async_fn only inside block"
        );
        assert!(
            stripped[18].in_drop_impl && !stripped[14].in_drop_impl,
            "std::ops::Drop impl must set in_drop_impl"
        );
    }

    #[test]
    fn ast_regions_fall_back_on_syntax_error() {
        let broken = "fn broken( {\n#[cfg(test)]\nmod tests {\nlet x = 1;\n}\n";
        let ast_stripped = strip_with_ast(broken);
        let lex_stripped = strip_rust_file(broken);
        assert_eq!(ast_stripped.len(), lex_stripped.len());
        assert_eq!(ast_stripped[3].in_test, lex_stripped[3].in_test);
    }

    #[test]
    fn ast_regions_honor_file_level_inner_cfg_test() {
        let test_file = "#![cfg(test)]\nfn helper() { let _ = Some(1).unwrap(); }\n";
        let stripped_test = strip_with_ast(test_file);
        assert!(stripped_test.iter().all(|l| l.in_test));

        let prod_file = "#![cfg(not(test))]\nfn prod() {}\n";
        let stripped_prod = strip_with_ast(prod_file);
        assert!(stripped_prod.iter().all(|l| !l.in_test));
    }
}
