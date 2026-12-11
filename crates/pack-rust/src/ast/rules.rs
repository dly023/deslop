//! AST-backed signature rules (`RUST_BORROWED_OWNED_PARAM`, `RUST_RAW_BOOL_PARAM`,
//! `RUST_BOX_DYN_ERROR_API`) with transparent lexical fallback when parsing fails.

use core_contract::types::Finding;
use core_scanner::walker::ScannedFile;
use syn::spanned::Spanned;
use syn::visit::{self, Visit};
use syn::{
    File, FnArg, GenericArgument, ImplItemFn, ItemFn, ItemMacro, ItemTrait, Macro, PathArguments,
    ReturnType, Signature, TraitItemFn, Type, TypeParamBound, Visibility,
};

use crate::ast::macro_descent::{
    MAX_MACRO_DEPTH, parse_macro_body, visit_item_macro_body, visit_parsed_macro_body,
};
use crate::scan_checks::{has_box_dyn_error_pub_api, has_raw_bool_param, make_finding};
use crate::scan_idioms::has_borrowed_owned_param;
use crate::strip::StrippedLine;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ApiVisibility {
    Public,
    NonPublic,
}

impl ApiVisibility {
    fn from_syn(vis: &Visibility) -> Self {
        if matches!(vis, Visibility::Public(_)) {
            Self::Public
        } else {
            Self::NonPublic
        }
    }
}

/// Evaluates signature-level rules on production code, using `syn::File` when available
/// and falling back to line-based lexical heuristics when parsing fails.
pub(crate) fn collect_signature_findings(
    file: &ScannedFile,
    raw_lines: &[&str],
    stripped: &[StrippedLine],
    parsed: Option<&File>,
    findings: &mut Vec<Finding>,
) {
    if !file.scope.is_production_code() {
        return;
    }
    let Some(ast_file) = parsed else {
        collect_lexical_fallback(file, raw_lines, stripped, findings);
        return;
    };
    let mut visitor = SignatureVisitor {
        file,
        raw_lines,
        stripped,
        trait_vis: ApiVisibility::NonPublic,
        macro_depth: 0,
        findings,
    };
    visitor.visit_file(ast_file);
}

fn collect_lexical_fallback(
    file: &ScannedFile,
    raw_lines: &[&str],
    stripped: &[StrippedLine],
    findings: &mut Vec<Finding>,
) {
    for (idx, line) in stripped.iter().enumerate() {
        if line.in_test {
            continue;
        }
        let line_no = idx + 1;
        let raw_line = raw_lines.get(idx).copied().unwrap_or("").trim();
        if has_borrowed_owned_param(stripped, idx) {
            findings.push(make_finding(
                "RUST_BORROWED_OWNED_PARAM",
                file,
                line_no,
                raw_line,
            ));
        }
        if has_raw_bool_param(stripped, idx) {
            findings.push(make_finding("RUST_RAW_BOOL_PARAM", file, line_no, raw_line));
        }
        if has_box_dyn_error_pub_api(stripped, idx) {
            findings.push(make_finding(
                "RUST_BOX_DYN_ERROR_API",
                file,
                line_no,
                raw_line,
            ));
        }
    }
}

struct SignatureVisitor<'a> {
    file: &'a ScannedFile,
    raw_lines: &'a [&'a str],
    stripped: &'a [StrippedLine],
    trait_vis: ApiVisibility,
    macro_depth: u8,
    findings: &'a mut Vec<Finding>,
}

impl SignatureVisitor<'_> {
    fn check_sig(&mut self, sig: &Signature, api_vis: ApiVisibility) {
        let line_no = sig.span().start().line;
        if self
            .stripped
            .get(line_no.saturating_sub(1))
            .is_some_and(|l| l.in_test)
        {
            return;
        }
        let raw_line = self
            .raw_lines
            .get(line_no.saturating_sub(1))
            .copied()
            .unwrap_or("")
            .trim();

        if sig_has_borrowed_owned_param(sig) {
            self.findings.push(make_finding(
                "RUST_BORROWED_OWNED_PARAM",
                self.file,
                line_no,
                raw_line,
            ));
        }
        if sig_has_raw_bool_param(sig) {
            self.findings.push(make_finding(
                "RUST_RAW_BOOL_PARAM",
                self.file,
                line_no,
                raw_line,
            ));
        }
        if api_vis == ApiVisibility::Public && sig_returns_box_dyn_error(sig) {
            self.findings.push(make_finding(
                "RUST_BOX_DYN_ERROR_API",
                self.file,
                line_no,
                raw_line,
            ));
        }
    }
}

impl<'ast> Visit<'ast> for SignatureVisitor<'_> {
    fn visit_item_trait(&mut self, node: &'ast ItemTrait) {
        let prev = self.trait_vis;
        self.trait_vis = ApiVisibility::from_syn(&node.vis);
        visit::visit_item_trait(self, node);
        self.trait_vis = prev;
    }

    fn visit_item_fn(&mut self, node: &'ast ItemFn) {
        self.check_sig(&node.sig, ApiVisibility::from_syn(&node.vis));
        visit::visit_item_fn(self, node);
    }

    fn visit_impl_item_fn(&mut self, node: &'ast ImplItemFn) {
        self.check_sig(&node.sig, ApiVisibility::from_syn(&node.vis));
        visit::visit_impl_item_fn(self, node);
    }

    fn visit_trait_item_fn(&mut self, node: &'ast TraitItemFn) {
        self.check_sig(&node.sig, self.trait_vis);
        visit::visit_trait_item_fn(self, node);
    }

    fn visit_item_macro(&mut self, node: &'ast ItemMacro) {
        visit_item_macro_body(self, node);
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

fn unwrap_type_wrappers(mut ty: &Type) -> &Type {
    loop {
        match ty {
            Type::Paren(p) => ty = &p.elem,
            _ => return ty,
        }
    }
}

fn sig_has_borrowed_owned_param(sig: &Signature) -> bool {
    sig.inputs.iter().any(|arg| match arg {
        FnArg::Typed(pt) => is_borrowed_owned_type(&pt.ty),
        FnArg::Receiver(_) => false,
    })
}

fn is_borrowed_owned_type(ty: &Type) -> bool {
    let Type::Reference(r) = unwrap_type_wrappers(ty) else {
        return false;
    };
    if r.mutability.is_some() {
        return false;
    }
    let Type::Path(tp) = unwrap_type_wrappers(&r.elem) else {
        return false;
    };
    let Some(last) = tp.path.segments.last() else {
        return false;
    };
    if last.ident == "String" && matches!(last.arguments, PathArguments::None) {
        return true;
    }
    (last.ident == "Vec" || last.ident == "Box")
        && matches!(last.arguments, PathArguments::AngleBracketed(_))
}

fn sig_has_raw_bool_param(sig: &Signature) -> bool {
    sig.inputs.iter().any(|arg| match arg {
        FnArg::Typed(pt) => {
            matches!(unwrap_type_wrappers(&pt.ty), Type::Path(tp) if tp.qself.is_none() && tp.path.is_ident("bool"))
        }
        FnArg::Receiver(_) => false,
    })
}

fn sig_returns_box_dyn_error(sig: &Signature) -> bool {
    let ReturnType::Type(_, ret_ty) = &sig.output else {
        return false;
    };
    type_contains_box_dyn_error(ret_ty)
}

fn type_contains_box_dyn_error(ty: &Type) -> bool {
    match unwrap_type_wrappers(ty) {
        Type::Path(tp) => {
            if let Some(last) = tp.path.segments.last()
                && last.ident == "Box"
                && let PathArguments::AngleBracketed(args) = &last.arguments
                && args.args.iter().any(|arg| match arg {
                    GenericArgument::Type(inner) => is_dyn_error_trait_object(inner),
                    _ => false,
                })
            {
                return true;
            }
            tp.path.segments.iter().any(|seg| match &seg.arguments {
                PathArguments::AngleBracketed(args) => args.args.iter().any(|arg| match arg {
                    GenericArgument::Type(inner) => type_contains_box_dyn_error(inner),
                    _ => false,
                }),
                PathArguments::Parenthesized(_) | PathArguments::None => false,
            })
        }
        Type::Tuple(t) => t.elems.iter().any(type_contains_box_dyn_error),
        Type::Reference(r) => type_contains_box_dyn_error(&r.elem),
        Type::Slice(s) => type_contains_box_dyn_error(&s.elem),
        Type::Array(a) => type_contains_box_dyn_error(&a.elem),
        _ => false,
    }
}

fn is_dyn_error_trait_object(ty: &Type) -> bool {
    let Type::TraitObject(to) = unwrap_type_wrappers(ty) else {
        return false;
    };
    to.bounds.iter().any(|bound| match bound {
        TypeParamBound::Trait(tb) => tb
            .path
            .segments
            .last()
            .is_some_and(|seg| seg.ident == "Error"),
        _ => false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::regions::strip_rust_with_parsed_ast;
    use core_contract::types::{FileScope, Lang};
    use core_scanner::walker::new_scanned_file;

    fn test_file(src: &str) -> Vec<Finding> {
        let file = new_scanned_file(
            "src/lib.rs".to_string(),
            "src/lib.rs".into(),
            Lang::Rust,
            FileScope::Production,
        );
        let raw_lines: Vec<&str> = src.lines().collect();
        let parsed = syn::parse_file(src).ok();
        let stripped = strip_rust_with_parsed_ast(src, parsed.as_ref());
        let mut findings = Vec::new();
        collect_signature_findings(&file, &raw_lines, &stripped, parsed.as_ref(), &mut findings);
        findings
    }

    #[test]
    fn detects_multiline_signatures_at_signature_start_line() {
        let src = "\
pub fn process<T>(
    a: i32,
    b: u32,
    c: u64,
    d: &str,
    e: &[u8],
    name: &String,
    verbose:
        bool,
    extra: Option<T>,
    flag: &mut Vec<u8>,
) -> std::result::Result<
    Vec<T>,
    Box<dyn std::error::Error + Send + Sync>,
>
where
    T: Clone,
{
    let _ = (a, b, c, d, e, name, verbose, extra, flag);
    Ok(Vec::new())
}

fn private_helper() -> Result<(), Box<dyn std::error::Error>> {
    Ok(())
}

#[cfg(test)]
mod tests {
    pub fn ignored_in_test(s: &String, b: bool) -> Result<(), Box<dyn std::error::Error>> {
        let _ = (s, b);
        Ok(())
    }
}
";
        assert!(syn::parse_file(src).is_ok());
        let findings = test_file(src);
        let ids_and_lines: Vec<(&str, usize)> = findings
            .iter()
            .map(|f| (f.rule_id.as_str(), f.line))
            .collect();
        assert_eq!(
            ids_and_lines,
            vec![
                ("RUST_BORROWED_OWNED_PARAM", 1),
                ("RUST_RAW_BOOL_PARAM", 1),
                ("RUST_BOX_DYN_ERROR_API", 1),
            ]
        );
    }

    #[test]
    fn falls_back_to_lexical_when_syntax_is_invalid() {
        let broken = "pub fn broken(s: &String, force: bool) -> Result<(), Box<dyn Error>> {\n    let unfinished = (\n";
        let findings = test_file(broken);
        assert_eq!(findings.len(), 3);
        assert!(findings.iter().all(|f| f.line == 1));
    }

    #[test]
    fn covers_borrowed_owned_variants_trait_impl_paren_and_compound_error_returns() {
        let src = "\
pub fn vec_ref(v: &Vec<u8>) {}
pub fn box_ref(b: &Box<str>) {}
pub fn paren_bool(f: (bool)) {}
pub fn clean_alias_and_opt(v: &Vec, o: &Option<i32>) -> Box<dyn std::fmt::Display> { todo!() }
pub fn tup() -> (i32, Box<dyn std::error::Error>) { todo!() }
pub fn ref_err() -> &'static Box<dyn std::error::Error> { todo!() }
pub fn slice_err() -> &'static [Box<dyn std::error::Error>] { todo!() }
pub fn arr_err() -> [Box<dyn std::error::Error>; 1] { todo!() }
pub trait PubApi { fn api_m(&self, b: bool) -> Box<dyn std::error::Error>; }
trait PrivApi { fn priv_m(&self) -> Box<dyn std::error::Error>; }
impl PubApi for () { fn api_m(&self, b: bool) -> Box<dyn std::error::Error> { todo!() } }
";
        assert!(syn::parse_file(src).is_ok());
        let findings = test_file(src);
        let summary: Vec<(&str, usize)> = findings
            .iter()
            .map(|f| (f.rule_id.as_str(), f.line))
            .collect();
        assert_eq!(
            summary,
            vec![
                ("RUST_BORROWED_OWNED_PARAM", 1),
                ("RUST_BORROWED_OWNED_PARAM", 2),
                ("RUST_RAW_BOOL_PARAM", 3),
                ("RUST_BOX_DYN_ERROR_API", 5),
                ("RUST_BOX_DYN_ERROR_API", 6),
                ("RUST_BOX_DYN_ERROR_API", 7),
                ("RUST_BOX_DYN_ERROR_API", 8),
                ("RUST_RAW_BOOL_PARAM", 9),
                ("RUST_BOX_DYN_ERROR_API", 9),
                ("RUST_RAW_BOOL_PARAM", 11),
            ]
        );
    }

    #[test]
    fn descends_into_cfg_if_prod_branches_and_skips_cfg_test_branch() {
        let src = "\
cfg_if::cfg_if! {
    if #[cfg(unix)] {
        pub fn unix_api(s: &String, b: bool) {}
    } else if #[cfg(test)] {
        pub fn test_only_api(s: &String, b: bool) {}
    } else {
        pub fn clean_fallback(s: &str) {}
    }
}
macro_rules! ignore_def { () => { pub fn mac_api(s: &String) {} } }
";
        let findings = test_file(src);
        let summary: Vec<(&str, usize)> = findings
            .iter()
            .map(|f| (f.rule_id.as_str(), f.line))
            .collect();
        assert_eq!(
            summary,
            vec![("RUST_BORROWED_OWNED_PARAM", 3), ("RUST_RAW_BOOL_PARAM", 3),]
        );

        let siblings = "m1!(fn a() {});\nm2!(fn b() {});\nm3!(fn c() {});\nm4!(fn d() {});\ncfg_if::cfg_if! { if #[cfg(unix)] { pub fn fifth(b: bool) {} } }\n";
        let sib_hits = test_file(siblings);
        assert_eq!(sib_hits.len(), 1);
        assert_eq!(sib_hits[0].rule_id, "RUST_RAW_BOOL_PARAM");
        assert_eq!(sib_hits[0].line, 5);
    }
}
