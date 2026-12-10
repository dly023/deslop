//! AST + lexical public surface extraction for `local_api`.

use std::fs::{self, File};
use std::io::Read;
use std::path::Path;

use syn::spanned::Spanned;
use syn::{AttrStyle, Expr, ExprLit, Fields, Item, Lit, Meta, Visibility};

use crate::ast::regions::{has_test_attr, item_attrs};

const MAX_READ_BYTES: u64 = 256 * 1024;
const MAX_DOC_LINES: usize = 6;
const MAX_PUB_ITEMS: usize = 60;

pub(crate) fn read_bounded_non_symlink(path: &Path) -> Result<String, String> {
    let meta = fs::symlink_metadata(path)
        .map_err(|e| format!("Could not inspect '{}': {e}.", path.display()))?;
    if meta.file_type().is_symlink() {
        return Err(format!(
            "Refusing to read symlink '{}': expected a regular source file.",
            path.display()
        ));
    }
    let file =
        File::open(path).map_err(|e| format!("Could not open '{}': {e}.", path.display()))?;
    let mut buf = Vec::new();
    file.take(MAX_READ_BYTES)
        .read_to_end(&mut buf)
        .map_err(|e| format!("Could not read '{}': {e}.", path.display()))?;
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

pub(crate) fn extract_surface_from_root(
    lib_path: &Path,
) -> Result<(Vec<String>, Vec<String>), String> {
    let src_raw = read_bounded_non_symlink(lib_path)?;
    let Ok(parsed) = syn::parse_file(&src_raw) else {
        return Ok(extract_lib_surface_lexical(&src_raw));
    };
    let docs = extract_inner_docs_ast(&parsed.attrs);
    let mut items = Vec::new();
    let src_dir = lib_path.parent();
    for item in &parsed.items {
        if items.len() >= MAX_PUB_ITEMS {
            break;
        }
        if has_test_attr(item_attrs(item)) {
            continue;
        }
        if let Some(sig) = format_pub_item(&src_raw, item, "") {
            items.push(sig);
        }
        if let Item::Mod(m) = item
            && matches!(m.vis, Visibility::Public(_))
            && items.len() < MAX_PUB_ITEMS
        {
            collect_mod_children(m, &src_raw, src_dir, &mut items);
        }
    }
    Ok((docs, items))
}

fn collect_mod_children(
    m: &syn::ItemMod,
    parent_src: &str,
    src_dir: Option<&Path>,
    items: &mut Vec<String>,
) {
    let prefix = m.ident.to_string();
    if let Some((_, sub_items)) = &m.content {
        for sub in sub_items {
            if items.len() >= MAX_PUB_ITEMS {
                break;
            }
            if let Some(sig) = format_pub_item(parent_src, sub, &prefix) {
                items.push(sig);
            }
        }
        return;
    }
    let Some(dir) = src_dir else {
        return;
    };
    let cand_rs = dir.join(format!("{prefix}.rs"));
    let cand_mod = dir.join(&prefix).join("mod.rs");
    let sub_path = if cand_rs.is_file() {
        cand_rs
    } else if cand_mod.is_file() {
        cand_mod
    } else {
        return;
    };
    let Ok(sub_raw) = read_bounded_non_symlink(&sub_path) else {
        return;
    };
    if let Ok(sub_parsed) = syn::parse_file(&sub_raw) {
        for sub in &sub_parsed.items {
            if items.len() >= MAX_PUB_ITEMS {
                break;
            }
            if let Some(sig) = format_pub_item(&sub_raw, sub, &prefix) {
                items.push(sig);
            }
        }
    } else {
        let (_, lex_items) = extract_lib_surface_lexical(&sub_raw);
        for sig in lex_items {
            if items.len() >= MAX_PUB_ITEMS {
                break;
            }
            items.push(format!("{prefix}::{sig}"));
        }
    }
}

fn extract_inner_docs_ast(attrs: &[syn::Attribute]) -> Vec<String> {
    let mut docs = Vec::new();
    for attr in attrs {
        if !matches!(attr.style, AttrStyle::Inner(_)) || !attr.path().is_ident("doc") {
            continue;
        }
        if let Meta::NameValue(nv) = &attr.meta
            && let Expr::Lit(ExprLit {
                lit: Lit::Str(s), ..
            }) = &nv.value
        {
            for line in s.value().lines() {
                let trimmed = line.trim();
                if !trimmed.is_empty() && docs.len() < MAX_DOC_LINES {
                    docs.push(trimmed.to_string());
                }
            }
        }
    }
    docs
}

fn format_pub_item(src: &str, item: &Item, prefix: &str) -> Option<String> {
    let (vis, end, ident_span, suffix) = match item {
        Item::Fn(i) => (
            &i.vis,
            i.block.brace_token.span.open().byte_range().start,
            Some(i.sig.ident.span()),
            " { ... }",
        ),
        Item::Struct(i) => {
            let end = match &i.fields {
                Fields::Named(f) => f.brace_token.span.open().byte_range().start,
                _ => i.span().byte_range().end,
            };
            let sfx = if matches!(i.fields, Fields::Named(_)) {
                " { ... }"
            } else {
                ""
            };
            (&i.vis, end, Some(i.ident.span()), sfx)
        }
        Item::Enum(i) => (
            &i.vis,
            i.brace_token.span.open().byte_range().start,
            Some(i.ident.span()),
            " { ... }",
        ),
        Item::Trait(i) => (
            &i.vis,
            i.brace_token.span.open().byte_range().start,
            Some(i.ident.span()),
            " { ... }",
        ),
        Item::Type(i) => (&i.vis, i.span().byte_range().end, Some(i.ident.span()), ""),
        Item::Const(i) => {
            let start = i.vis.span().byte_range().start;
            let full_end = i.span().byte_range().end;
            if full_end.saturating_sub(start) <= 100 {
                (&i.vis, full_end, Some(i.ident.span()), "")
            } else {
                (
                    &i.vis,
                    i.ty.span().byte_range().end,
                    Some(i.ident.span()),
                    ";",
                )
            }
        }
        Item::Mod(i) => {
            let end = if i.content.is_some() {
                i.ident.span().byte_range().end
            } else {
                i.span().byte_range().end
            };
            let sfx = if i.content.is_some() { " { ... }" } else { "" };
            (&i.vis, end, Some(i.ident.span()), sfx)
        }
        Item::Use(i) => (&i.vis, i.span().byte_range().end, None, ""),
        _ => return None,
    };
    if !matches!(vis, Visibility::Public(_)) || has_test_attr(item_attrs(item)) {
        return None;
    }
    let start = vis.span().byte_range().start;
    let raw = if prefix.is_empty() {
        format!("{}{suffix}", src.get(start..end)?)
    } else if let Some(id_sp) = ident_span {
        let ir = id_sp.byte_range();
        let head = src.get(start..ir.start)?;
        let ident = src.get(ir.start..ir.end)?;
        let tail = src.get(ir.end..end)?;
        format!("{head}{prefix}::{ident}{tail}{suffix}")
    } else {
        format!("{}{suffix} // in {prefix}", src.get(start..end)?)
    };
    Some(raw.split_whitespace().collect::<Vec<_>>().join(" "))
}

fn extract_lib_surface_lexical(src: &str) -> (Vec<String>, Vec<String>) {
    let mut docs = Vec::new();
    let mut items = Vec::new();
    let lines: Vec<&str> = src.lines().collect();
    let mut brace_depth = 0isize;
    let mut idx = 0usize;

    while idx < lines.len() {
        let trimmed = lines[idx].trim();
        if brace_depth == 0 && trimmed.starts_with("//!") && docs.len() < MAX_DOC_LINES {
            let doc_line = trimmed.trim_start_matches("//!").trim();
            if !doc_line.is_empty() {
                docs.push(doc_line.to_string());
            }
        }
        if brace_depth == 0 && items.len() < MAX_PUB_ITEMS && is_top_level_pub_decl(trimmed) {
            let (sig, consumed) = collect_pub_signature(&lines, idx);
            items.push(sig);
            for line in &lines[idx..idx + consumed] {
                brace_depth += count_braces(line);
            }
            idx += consumed;
            continue;
        }
        brace_depth += count_braces(lines[idx]);
        idx += 1;
    }
    (docs, items)
}

fn is_top_level_pub_decl(trimmed: &str) -> bool {
    const PREFIXES: &[&str] = &[
        "pub mod ",
        "pub struct ",
        "pub enum ",
        "pub trait ",
        "pub fn ",
        "pub async fn ",
        "pub const fn ",
        "pub type ",
        "pub const ",
        "pub use ",
    ];
    PREFIXES.iter().any(|p| trimmed.starts_with(p))
}

fn collect_pub_signature(lines: &[&str], start: usize) -> (String, usize) {
    let mut joined = String::new();
    let mut consumed = 0usize;
    for raw in lines.iter().skip(start).take(6) {
        consumed += 1;
        let part = raw.trim();
        if !joined.is_empty() {
            joined.push(' ');
        }
        if let Some(pos) = part.find('{') {
            let head = part[..pos].trim_end();
            joined.push_str(head);
            joined.push_str(" { ... }");
            break;
        }
        joined.push_str(part);
        if part.ends_with(';') {
            break;
        }
    }
    (joined, consumed.max(1))
}

fn count_braces(line: &str) -> isize {
    let opens = isize::try_from(line.matches('{').count()).unwrap_or(0);
    let closes = isize::try_from(line.matches('}').count()).unwrap_or(0);
    opens - closes
}
