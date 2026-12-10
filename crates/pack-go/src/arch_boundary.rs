//! Clean-room zero-dependency checker for `.go-arch-lint.yml` (v3) component and vendor boundaries.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use core_contract::types::{FileScope, Finding, Lang, Layer, Severity};
use core_scanner::walker::{ScannedFile, read_file_text};

#[derive(Debug, Default)]
struct ArchSpec {
    workdir: String,
    dep_on_any_vendor: bool,
    exclude: Vec<String>,
    components: BTreeMap<String, Vec<String>>,
    common_components: BTreeSet<String>,
    vendors: BTreeMap<String, Vec<String>>,
    common_vendors: BTreeSet<String>,
    deps: BTreeMap<String, ComponentRule>,
}

#[derive(Debug, Default)]
struct ComponentRule {
    may_depend_on: BTreeSet<String>,
    can_use: BTreeSet<String>,
    any_project_deps: bool,
    any_vendor_deps: bool,
}

/// Evaluates Go package imports against `.go-arch-lint.yml` when present in `root`.
#[must_use]
pub fn check_go_arch_boundaries(root: &Path, files: &[ScannedFile]) -> Vec<Finding> {
    let arch_path = root.join(".go-arch-lint.yml");
    let mod_path = root.join("go.mod");
    if !arch_path.is_file() || !mod_path.is_file() {
        return Vec::new();
    }
    let (Ok(arch_raw), Ok(mod_raw)) = (
        fs::read_to_string(&arch_path),
        fs::read_to_string(&mod_path),
    ) else {
        return Vec::new();
    };
    let Some(module_name) = parse_go_module(&mod_raw) else {
        return Vec::new();
    };
    let spec = parse_arch_yaml(&arch_raw);

    let go_prod: Vec<&ScannedFile> = files
        .iter()
        .filter(|f| f.lang == Lang::Go && !f.is_manifest && f.scope == FileScope::Production)
        .filter(|f| in_workdir(&f.rel_path, &spec.workdir, &spec.exclude))
        .collect();
    if go_prod.is_empty() {
        return Vec::new();
    }

    let pkg_of = |rel: &str| -> String {
        let dir = rel.rsplit_once('/').map_or("", |(d, _)| d);
        strip_workdir(dir, &spec.workdir)
    };

    let mut comp_file_counts: BTreeMap<String, usize> = BTreeMap::new();
    for comp in spec.components.keys() {
        comp_file_counts.insert(comp.clone(), 0);
    }
    for f in &go_prod {
        let pkg = pkg_of(&f.rel_path);
        for (comp, globs) in &spec.components {
            if globs.iter().any(|g| glob_matches(g, &pkg))
                && let Some(cnt) = comp_file_counts.get_mut(comp)
            {
                *cnt += 1;
            }
        }
    }

    let mut file_component: BTreeMap<String, Option<String>> = BTreeMap::new();
    let mut pkg_to_components: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for f in &go_prod {
        let pkg = pkg_of(&f.rel_path);
        let winner = pick_winning_component(&pkg, &spec.components, &comp_file_counts);
        if let Some(ref comp) = winner {
            pkg_to_components
                .entry(pkg)
                .or_default()
                .insert(comp.clone());
        }
        file_component.insert(f.rel_path.clone(), winner);
    }

    let mut findings = Vec::new();
    for f in &go_prod {
        let Some(comp) = file_component.get(&f.rel_path).and_then(|c| c.as_ref()) else {
            findings.push(arch_finding(
                &f.rel_path,
                1,
                format!(
                    "Go package file '{}' does not match any `components.*.in` pattern in .go-arch-lint.yml.",
                    f.rel_path
                ),
                "Assign every production Go package to an explicit architectural component in .go-arch-lint.yml.",
                &f.rel_path,
            ));
            continue;
        };

        let Some(src) = read_file_text(f) else {
            continue;
        };
        let rule = spec.deps.get(comp);
        for (imp, line) in parse_go_imports(src) {
            let first_seg = imp.split('/').next().unwrap_or("");
            if !first_seg.contains('.') {
                continue;
            }
            if imp == module_name || imp.starts_with(&format!("{module_name}/")) {
                let rel_pkg = imp
                    .strip_prefix(&format!("{module_name}/"))
                    .unwrap_or("")
                    .to_string();
                let target_pkg = strip_workdir(&rel_pkg, &spec.workdir);
                let any_proj = rule.is_some_and(|r| r.any_project_deps);
                if any_proj {
                    continue;
                }
                let target_comps = pkg_to_components.get(&target_pkg);
                let allowed = target_comps.is_some_and(|tcs| {
                    tcs.iter().any(|tc| {
                        spec.common_components.contains(tc)
                            || rule.is_some_and(|r| r.may_depend_on.contains(tc))
                    })
                });
                if !allowed {
                    findings.push(arch_finding(
                        &f.rel_path,
                        line,
                        format!("Component '{comp}' imports forbidden project package '{imp}'."),
                        &format!(
                            "Remove this dependency or update `deps.{comp}.mayDependOn` in .go-arch-lint.yml if intended."
                        ),
                        &imp,
                    ));
                }
            } else {
                let any_vendor = spec.dep_on_any_vendor || rule.is_some_and(|r| r.any_vendor_deps);
                if any_vendor {
                    continue;
                }
                let allowed = vendor_allowed(
                    &imp,
                    &spec.common_vendors,
                    rule.map(|r| &r.can_use),
                    &spec.vendors,
                );
                if !allowed {
                    findings.push(arch_finding(
                        &f.rel_path,
                        line,
                        format!("Component '{comp}' imports unapproved vendor package '{imp}'."),
                        &format!(
                            "Declare the vendor in .go-arch-lint.yml and add it to `deps.{comp}.canUse`, or use a pure stdlib alternative."
                        ),
                        &imp,
                    ));
                }
            }
        }
    }

    findings
}

fn vendor_allowed(
    imp: &str,
    common: &BTreeSet<String>,
    can_use: Option<&BTreeSet<String>>,
    vendors: &BTreeMap<String, Vec<String>>,
) -> bool {
    let matches_vendor = |vendor_name: &str| -> bool {
        vendors
            .get(vendor_name)
            .is_some_and(|globs| globs.iter().any(|g| glob_matches(g, imp)))
    };
    common.iter().any(|v| matches_vendor(v))
        || can_use.is_some_and(|set| set.iter().any(|v| matches_vendor(v)))
}

fn pick_winning_component(
    pkg: &str,
    components: &BTreeMap<String, Vec<String>>,
    counts: &BTreeMap<String, usize>,
) -> Option<String> {
    let mut candidates: Vec<(&str, usize, usize)> = Vec::new();
    for (name, globs) in components {
        if globs.iter().any(|g| glob_matches(g, pkg)) {
            let file_count = counts.get(name).copied().unwrap_or(usize::MAX);
            let slashes = globs
                .iter()
                .map(|g| g.matches('/').count())
                .max()
                .unwrap_or(0);
            candidates.push((name.as_str(), file_count, slashes));
        }
    }
    candidates.sort_by(|a, b| {
        a.1.cmp(&b.1)
            .then_with(|| b.2.cmp(&a.2))
            .then_with(|| b.0.len().cmp(&a.0.len()))
            .then_with(|| a.0.cmp(b.0))
    });
    candidates.first().map(|(n, _, _)| (*n).to_string())
}

fn glob_matches(pattern: &str, candidate: &str) -> bool {
    let pat = pattern.trim_matches('/');
    let cand = candidate.trim_matches('/');
    if pat == cand {
        return true;
    }
    let pat_segs: Vec<&str> = pat.split('/').filter(|s| !s.is_empty()).collect();
    let cand_segs: Vec<&str> = cand.split('/').filter(|s| !s.is_empty()).collect();
    seg_match(&pat_segs, &cand_segs)
}

fn seg_match(pat: &[&str], cand: &[&str]) -> bool {
    if pat.is_empty() {
        return cand.is_empty();
    }
    if pat[0] == "**" {
        if pat.len() == 1 {
            return true;
        }
        return (0..=cand.len()).any(|i| seg_match(&pat[1..], &cand[i..]));
    }
    if cand.is_empty() {
        return false;
    }
    if pat[0] == "*" || pat[0] == cand[0] {
        return seg_match(&pat[1..], &cand[1..]);
    }
    false
}

fn parse_go_module(mod_raw: &str) -> Option<String> {
    for raw in mod_raw.lines() {
        let clean = raw.split("//").next().unwrap_or("").trim();
        if let Some(rest) = clean.strip_prefix("module ") {
            return Some(rest.trim().trim_matches('"').to_string());
        }
    }
    None
}

fn parse_go_imports(src: &str) -> Vec<(String, usize)> {
    let mut out = Vec::new();
    let mut in_group = false;
    for (idx, raw) in src.lines().enumerate() {
        let line = raw.split("//").next().unwrap_or("").trim();
        if line.starts_with("package ") || line.is_empty() {
            continue;
        }
        if !in_group {
            if let Some(after) = line.strip_prefix("import") {
                let tail = after.trim();
                if tail.starts_with('(') {
                    in_group = true;
                    if let Some(imp) = extract_quoted(tail) {
                        out.push((imp, idx + 1));
                    }
                    if tail.contains(')') {
                        in_group = false;
                    }
                } else if let Some(imp) = extract_quoted(tail) {
                    out.push((imp, idx + 1));
                }
            } else if line.starts_with("func ")
                || line.starts_with("type ")
                || line.starts_with("var ")
                || line.starts_with("const ")
            {
                break;
            }
        } else {
            if let Some(imp) = extract_quoted(line) {
                out.push((imp, idx + 1));
            }
            if line.contains(')') {
                in_group = false;
            }
        }
    }
    out
}

fn extract_quoted(s: &str) -> Option<String> {
    let (_, after) = s.split_once('"')?;
    let (body, _) = after.split_once('"')?;
    if body.is_empty() {
        None
    } else {
        Some(body.to_string())
    }
}

fn in_workdir(rel: &str, workdir: &str, exclude: &[String]) -> bool {
    let wd = workdir.trim_matches('/');
    if !wd.is_empty() && wd != "." && !rel.starts_with(&format!("{wd}/")) {
        return false;
    }
    !exclude
        .iter()
        .any(|ex| rel == ex || rel.starts_with(&format!("{ex}/")))
}

fn strip_workdir(dir: &str, workdir: &str) -> String {
    let wd = workdir.trim_matches('/');
    if wd.is_empty() || wd == "." {
        return dir.to_string();
    }
    dir.strip_prefix(&format!("{wd}/"))
        .or_else(|| if dir == wd { Some("") } else { None })
        .unwrap_or(dir)
        .to_string()
}

fn parse_arch_yaml(raw: &str) -> ArchSpec {
    let mut spec = ArchSpec {
        workdir: ".".to_string(),
        ..ArchSpec::default()
    };
    let mut top = String::new();
    let mut sub = String::new();
    let mut sub_indent: Option<usize> = None;
    let mut list_target: Option<String> = None;

    for raw_line in raw.lines() {
        let clean = raw_line.split('#').next().unwrap_or("");
        if clean.trim().is_empty() {
            continue;
        }
        let indent = clean.len() - clean.trim_start().len();
        let trimmed = clean.trim();

        if let Some(item) = trimmed.strip_prefix("- ") {
            let val = unquote(item);
            match (top.as_str(), sub.as_str(), list_target.as_deref()) {
                ("exclude", _, _) => spec.exclude.push(val),
                ("commonComponents", _, _) => {
                    spec.common_components.insert(val);
                }
                ("commonVendors", _, _) => {
                    spec.common_vendors.insert(val);
                }
                ("components", comp, Some("in")) => {
                    spec.components
                        .entry(comp.to_string())
                        .or_default()
                        .push(val);
                }
                ("vendors", vend, Some("in")) => {
                    spec.vendors.entry(vend.to_string()).or_default().push(val);
                }
                ("deps", comp, Some("mayDependOn")) => {
                    spec.deps
                        .entry(comp.to_string())
                        .or_default()
                        .may_depend_on
                        .insert(val);
                }
                ("deps", comp, Some("canUse")) => {
                    spec.deps
                        .entry(comp.to_string())
                        .or_default()
                        .can_use
                        .insert(val);
                }
                _ => {}
            }
            continue;
        }

        let Some((k_raw, v_raw)) = trimmed.split_once(':') else {
            continue;
        };
        let key = k_raw.trim();
        let val = v_raw.trim();

        if indent == 0 {
            top = key.to_string();
            sub.clear();
            sub_indent = None;
            list_target = None;
            if key == "workdir" && !val.is_empty() {
                spec.workdir = unquote(val);
            } else if key == "commonComponents" && val.starts_with('[') {
                spec.common_components.extend(parse_inline_list(val));
            } else if key == "commonVendors" && val.starts_with('[') {
                spec.common_vendors.extend(parse_inline_list(val));
            }
            continue;
        }

        let is_sub_level = sub_indent.is_none_or(|si| indent <= si);
        if is_sub_level {
            sub_indent = Some(indent);
            sub = key.to_string();
            list_target = None;
            if top == "allow" && key == "depOnAnyVendor" {
                spec.dep_on_any_vendor = val == "true";
            } else if top == "components" && val.contains("in:") {
                let inner = val.trim_start_matches('{').trim_end_matches('}');
                if let Some((_, rhs)) = inner.split_once("in:") {
                    append_globs(&mut spec.components, &sub, parse_inline_or_scalar(rhs));
                }
            } else if top == "vendors" && val.contains("in:") {
                let inner = val.trim_start_matches('{').trim_end_matches('}');
                if let Some((_, rhs)) = inner.split_once("in:") {
                    append_globs(&mut spec.vendors, &sub, parse_inline_or_scalar(rhs));
                }
            }
        } else {
            list_target = Some(key.to_string());
            if top == "components" && key == "in" && !val.is_empty() {
                append_globs(&mut spec.components, &sub, parse_inline_or_scalar(val));
            } else if top == "vendors" && key == "in" && !val.is_empty() {
                append_globs(&mut spec.vendors, &sub, parse_inline_or_scalar(val));
            } else if top == "deps" {
                let entry = spec.deps.entry(sub.to_string()).or_default();
                match key {
                    "mayDependOn" if !val.is_empty() => {
                        entry.may_depend_on.extend(parse_inline_list(val));
                    }
                    "canUse" if !val.is_empty() => {
                        entry.can_use.extend(parse_inline_list(val));
                    }
                    "anyProjectDeps" => entry.any_project_deps = val == "true",
                    "anyVendorDeps" => entry.any_vendor_deps = val == "true",
                    _ => {}
                }
            }
        }
    }
    spec
}

fn append_globs(map: &mut BTreeMap<String, Vec<String>>, key: &str, vals: Vec<String>) {
    if let Some(existing) = map.get_mut(key) {
        existing.extend(vals);
    } else {
        map.insert(key.to_string(), vals);
    }
}

fn parse_inline_or_scalar(raw: &str) -> Vec<String> {
    let t = raw.trim();
    if t.starts_with('[') {
        parse_inline_list(t)
    } else if t.is_empty() {
        Vec::new()
    } else {
        vec![unquote(t)]
    }
}

fn parse_inline_list(raw: &str) -> Vec<String> {
    raw.trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .split(',')
        .map(unquote)
        .filter(|s| !s.is_empty())
        .collect()
}

fn unquote(s: &str) -> String {
    s.trim().trim_matches('"').trim_matches('\'').to_string()
}

fn arch_finding(file: &str, line: usize, what: String, fix: &str, snippet: &str) -> Finding {
    Finding {
        rule_id: "GO_ARCH_BOUNDARY".to_string(),
        lang: Lang::Go,
        layer: Layer::StaticD0,
        severity: Severity::Error,
        file: file.to_string(),
        line,
        what,
        why: "Unchecked cross-layer Go package imports erode component isolation and create tangled dependencies.".to_string(),
        fix: fix.to_string(),
        snippet: snippet.to_string(),
    }
}
