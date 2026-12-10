//! Strict lower-triangular crate dependency boundary verification (`CORE_BOUNDARY_DAG`).

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use core_contract::types::{Finding, Lang, Layer, Severity};

/// Checks `crates/*/Cargo.toml` (when present) against `layer_order` and workspace cycles.
#[must_use]
pub fn check_workspace_dag(root: &Path, layer_order: &[String]) -> Vec<Finding> {
    let crates_dir = root.join("crates");
    if !crates_dir.is_dir() {
        return Vec::new();
    }

    let Ok(entries) = fs::read_dir(&crates_dir) else {
        return Vec::new();
    };

    let mut crates: BTreeMap<String, CrateMeta> = BTreeMap::new();
    for entry in entries.flatten() {
        let dir = entry.path();
        let cargo_toml = dir.join("Cargo.toml");
        if !cargo_toml.is_file() {
            continue;
        }
        let Ok(raw) = fs::read_to_string(&cargo_toml) else {
            continue;
        };
        let Some(pkg_name) = parse_package_name(&raw) else {
            continue;
        };
        let rel = format!(
            "crates/{}/Cargo.toml",
            dir.file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(&pkg_name)
        );
        let deps = parse_workspace_dep_names(&raw);
        crates.insert(
            pkg_name,
            CrateMeta {
                rel_manifest: rel,
                deps,
            },
        );
    }

    let mut findings = Vec::new();
    if !layer_order.is_empty() {
        check_layer_ordering(&crates, layer_order, &mut findings);
    }
    check_cycles(&crates, &mut findings);
    findings
}

#[derive(Debug, Clone)]
struct CrateMeta {
    rel_manifest: String,
    deps: Vec<(String, usize)>,
}

fn check_layer_ordering(
    crates: &BTreeMap<String, CrateMeta>,
    layer_order: &[String],
    findings: &mut Vec<Finding>,
) {
    let rank_of = |name: &str| -> Option<usize> {
        let prefix = name.split('-').next()?;
        layer_order.iter().position(|layer| layer == prefix)
    };

    for (crate_name, meta) in crates {
        let Some(src_rank) = rank_of(crate_name) else {
            continue;
        };
        let src_prefix = crate_name.split('-').next().unwrap_or("");
        for (dep_name, line) in &meta.deps {
            if !crates.contains_key(dep_name) {
                continue;
            }
            let Some(dep_rank) = rank_of(dep_name) else {
                continue;
            };
            if dep_rank > src_rank {
                findings.push(Finding {
                    rule_id: "CORE_BOUNDARY_DAG".to_string(),
                    lang: Lang::Agnostic,
                    layer: Layer::StaticD0,
                    severity: Severity::Error,
                    file: meta.rel_manifest.clone(),
                    line: *line,
                    what: format!(
                        "Lower-layer crate '{crate_name}' depends on higher-layer crate '{dep_name}' (layer order: {}).",
                        layer_order.join(" -> ")
                    ),
                    why: "Upward dependencies invert the architecture, pull heavy dependencies into core modules, and cause rebuild cascades or dependency cycles.".to_string(),
                    fix: format!(
                        "Remove '{dep_name}' from '{}' and move shared types or traits down into a 'core-*' crate.",
                        meta.rel_manifest
                    ),
                    snippet: dep_name.clone(),
                });
            } else if src_prefix == "pack"
                && dep_name.starts_with("pack-")
                && dep_name != crate_name
            {
                findings.push(Finding {
                    rule_id: "CORE_BOUNDARY_DAG".to_string(),
                    lang: Lang::Agnostic,
                    layer: Layer::StaticD0,
                    severity: Severity::Error,
                    file: meta.rel_manifest.clone(),
                    line: *line,
                    what: format!(
                        "Language pack '{crate_name}' depends directly on sibling pack '{dep_name}'."
                    ),
                    why: "Language packs must stay isolated from each other so Rust, Go, and TypeScript support remain modular and independently testable.".to_string(),
                    fix: format!(
                        "Remove sibling pack dependency '{dep_name}' from '{}' and share cross-pack contracts via `core-*` instead.",
                        meta.rel_manifest
                    ),
                    snippet: dep_name.clone(),
                });
            }
        }
    }
}

fn check_cycles(crates: &BTreeMap<String, CrateMeta>, findings: &mut Vec<Finding>) {
    let mut state: BTreeMap<&str, u8> = BTreeMap::new();
    let mut path: Vec<&str> = Vec::new();
    let mut reported_cycles: BTreeSet<String> = BTreeSet::new();

    for name in crates.keys() {
        if !state.contains_key(name.as_str()) {
            dfs_cycle(
                name.as_str(),
                crates,
                &mut state,
                &mut path,
                &mut reported_cycles,
                findings,
            );
        }
    }
}

fn dfs_cycle<'a>(
    node: &'a str,
    crates: &'a BTreeMap<String, CrateMeta>,
    state: &mut BTreeMap<&'a str, u8>,
    path: &mut Vec<&'a str>,
    reported: &mut BTreeSet<String>,
    findings: &mut Vec<Finding>,
) {
    state.insert(node, 1);
    path.push(node);

    if let Some(meta) = crates.get(node) {
        for (dep, line) in &meta.deps {
            let Some((dep_key, _)) = crates.get_key_value(dep.as_str()) else {
                continue;
            };
            let dep_str = dep_key.as_str();
            match state.get(dep_str).copied().unwrap_or(0) {
                0 => dfs_cycle(dep_str, crates, state, path, reported, findings),
                1 => {
                    if let Some(pos) = path.iter().position(|&n| n == dep_str) {
                        let cycle_nodes = &path[pos..];
                        let cycle_label = format!("{} -> {dep_str}", cycle_nodes.join(" -> "));
                        if reported.insert(cycle_label.clone()) {
                            findings.push(Finding {
                                rule_id: "CORE_BOUNDARY_DAG".to_string(),
                                lang: Lang::Agnostic,
                                layer: Layer::StaticD0,
                                severity: Severity::Error,
                                file: meta.rel_manifest.clone(),
                                line: *line,
                                what: format!("Workspace crate dependency cycle detected: {cycle_label}."),
                                why: "Circular crate dependencies fail Cargo compilation and destroy modular layering.".to_string(),
                                fix: format!("Break the cycle by extracting shared abstractions between '{node}' and '{dep_str}' into a lower-layer crate."),
                                snippet: dep_str.to_string(),
                            });
                        }
                    }
                }
                _ => {}
            }
        }
    }

    path.pop();
    state.insert(node, 2);
}

fn parse_package_name(cargo_toml: &str) -> Option<String> {
    let mut in_pkg = false;
    for raw_line in cargo_toml.lines() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        if line.starts_with('[') {
            in_pkg = line == "[package]";
            continue;
        }
        if in_pkg
            && let Some((k, v)) = line.split_once('=')
            && k.trim() == "name"
        {
            return Some(v.trim().trim_matches('"').trim_matches('\'').to_string());
        }
    }
    None
}

fn parse_workspace_dep_names(cargo_toml: &str) -> Vec<(String, usize)> {
    let mut deps = Vec::new();
    let mut in_deps = false;
    for (idx, raw_line) in cargo_toml.lines().enumerate() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            let section = &line[1..line.len() - 1];
            in_deps = matches!(
                section,
                "dependencies" | "dev-dependencies" | "build-dependencies"
            );
            continue;
        }
        if !in_deps {
            continue;
        }
        if let Some((lhs, _)) = line.split_once('=') {
            let clean = lhs.trim().trim_end_matches(".workspace").trim();
            if !clean.is_empty() {
                deps.push((clean.to_string(), idx + 1));
            }
        }
    }
    deps
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dag_detects_upward_and_sibling_pack_dependencies() {
        let dir = std::env::temp_dir().join(format!("deslop-dag-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("crates/core-a")).unwrap();
        fs::create_dir_all(dir.join("crates/pack-rust")).unwrap();
        fs::create_dir_all(dir.join("crates/pack-go")).unwrap();

        fs::write(
            dir.join("crates/core-a/Cargo.toml"),
            "[package]\nname = \"core-a\"\n[dependencies]\npack-rust.workspace = true\n",
        )
        .unwrap();
        fs::write(
            dir.join("crates/pack-rust/Cargo.toml"),
            "[package]\nname = \"pack-rust\"\n[dependencies]\npack-go.workspace = true\n",
        )
        .unwrap();
        fs::write(
            dir.join("crates/pack-go/Cargo.toml"),
            "[package]\nname = \"pack-go\"\n[dependencies]\n",
        )
        .unwrap();

        let order = vec!["core".into(), "pack".into(), "cli".into()];
        let findings = check_workspace_dag(&dir, &order);
        let _ = fs::remove_dir_all(&dir);

        assert_eq!(findings.len(), 2);
        assert!(
            findings
                .iter()
                .any(|f| f.what.contains("core-a") && f.what.contains("pack-rust"))
        );
        assert!(findings.iter().any(|f| f.what.contains("sibling pack")));
    }
}
