//! Strict lower-triangular crate dependency boundary verification (`CORE_BOUNDARY_DAG`).

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use core_contract::types::{Finding, Lang, Layer, Severity};

use crate::dsm::{WorkspaceGraph, load_workspace_graph};

/// Checks `crates/*/Cargo.toml` against `layer_order`, `isolated_layers`, explicit `crate_order`, and workspace cycles.
#[must_use]
pub fn check_workspace_dag(
    root: &Path,
    layer_order: &[String],
    crate_order: &[String],
    isolated_layers: &[String],
) -> Vec<Finding> {
    let crates = load_workspace_graph(root);
    if crates.is_empty() {
        return Vec::new();
    }

    let mut findings = Vec::new();
    if !layer_order.is_empty() {
        check_layer_ordering(&crates, layer_order, isolated_layers, &mut findings);
    }
    if !crate_order.is_empty() {
        check_crate_ordering(&crates, crate_order, &mut findings);
    }
    check_cycles(&crates, &mut findings);
    findings
}

fn check_layer_ordering(
    crates: &WorkspaceGraph,
    layer_order: &[String],
    isolated_layers: &[String],
    findings: &mut Vec<Finding>,
) {
    let rank_of = |name: &str| -> Option<usize> {
        let prefix = name.split('-').next()?;
        layer_order.iter().position(|layer| layer == prefix)
    };
    let lowest_layer = layer_order.first().map_or("lower", String::as_str);

    for (crate_name, meta) in crates {
        let Some(src_rank) = rank_of(crate_name) else {
            continue;
        };
        let src_prefix = crate_name.split('-').next().unwrap_or("");
        let lower_hint = layer_order
            .get(..src_rank)
            .and_then(|s| s.last())
            .map_or(lowest_layer, String::as_str);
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
                        "Remove '{dep_name}' from '{}' and move shared types or traits down into a '{lowest_layer}-*' crate.",
                        meta.rel_manifest
                    ),
                    snippet: dep_name.clone(),
                });
            } else if dep_rank == src_rank
                && dep_name != crate_name
                && isolated_layers.iter().any(|layer| layer == src_prefix)
            {
                findings.push(Finding {
                    rule_id: "CORE_BOUNDARY_DAG".to_string(),
                    lang: Lang::Agnostic,
                    layer: Layer::StaticD0,
                    severity: Severity::Error,
                    file: meta.rel_manifest.clone(),
                    line: *line,
                    what: format!(
                        "Isolated-layer crate '{crate_name}' depends directly on sibling '{src_prefix}' crate '{dep_name}'."
                    ),
                    why: format!(
                        "Crates in isolated layer '{src_prefix}-*' must stay decoupled from peers so modules remain independent and individually testable."
                    ),
                    fix: format!(
                        "Remove sibling dependency '{dep_name}' from '{}' and share cross-module contracts via '{lower_hint}-*' instead.",
                        meta.rel_manifest
                    ),
                    snippet: dep_name.clone(),
                });
            }
        }
    }
}

fn check_crate_ordering(
    crates: &WorkspaceGraph,
    crate_order: &[String],
    findings: &mut Vec<Finding>,
) {
    let rank: BTreeMap<&str, usize> = crate_order
        .iter()
        .enumerate()
        .map(|(i, name)| (name.as_str(), i))
        .collect();

    for (crate_name, meta) in crates {
        let Some(&src_pos) = rank.get(crate_name.as_str()) else {
            findings.push(Finding {
                rule_id: "CORE_BOUNDARY_DAG".to_string(),
                lang: Lang::Agnostic,
                layer: Layer::StaticD0,
                severity: Severity::Error,
                file: meta.rel_manifest.to_string(),
                line: 1,
                what: format!(
                    "Workspace crate '{crate_name}' is missing from `crate_order` in deslop.toml."
                ),
                why: "Explicit `crate_order` prevents unreviewed intra-layer coupling and accidental upward edges."
                    .to_string(),
                fix: format!(
                    "Add \"{crate_name}\" to `crate_order` in deslop.toml at its intended lower-triangular position."
                ),
                snippet: crate_name.to_string(),
            });
            continue;
        };

        for (dep_name, line) in &meta.deps {
            if !crates.contains_key(dep_name) {
                continue;
            }
            let Some(&dep_pos) = rank.get(dep_name.as_str()) else {
                continue;
            };
            if dep_pos >= src_pos {
                findings.push(Finding {
                    rule_id: "CORE_BOUNDARY_DAG".to_string(),
                    lang: Lang::Agnostic,
                    layer: Layer::StaticD0,
                    severity: Severity::Error,
                    file: meta.rel_manifest.to_string(),
                    line: *line,
                    what: format!(
                        "Dependency '{crate_name}' -> '{dep_name}' creates an upper-triangular DSM entry relative to `crate_order`."
                    ),
                    why: "Dependencies must stay strictly below the DSM diagonal so foundational crates never pull in sibling or higher-level peers.".to_string(),
                    fix: format!(
                        "Remove '{dep_name}' from '{}' or invert the dependency into an earlier crate in `crate_order`.",
                        meta.rel_manifest
                    ),
                    snippet: dep_name.to_string(),
                });
            }
        }
    }
}

fn check_cycles(crates: &WorkspaceGraph, findings: &mut Vec<Finding>) {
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
    crates: &'a WorkspaceGraph,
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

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
        let isolated = vec!["pack".into()];
        let findings = check_workspace_dag(&dir, &order, &[], &isolated);
        let _ = fs::remove_dir_all(&dir);

        assert_eq!(findings.len(), 2);
        assert!(
            findings
                .iter()
                .any(|f| f.what.contains("core-a") && f.what.contains("pack-rust"))
        );
        assert!(
            findings
                .iter()
                .any(|f| f.what.contains("sibling 'pack' crate"))
        );
    }

    #[test]
    fn custom_isolated_layers_control_peer_isolation_and_hints() {
        let dir = std::env::temp_dir().join(format!("deslop-dag-iso-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("crates/domain-model")).unwrap();
        fs::create_dir_all(dir.join("crates/adapter-http")).unwrap();
        fs::create_dir_all(dir.join("crates/adapter-db")).unwrap();
        fs::write(
            dir.join("crates/domain-model/Cargo.toml"),
            "[package]\nname = \"domain-model\"\n[dependencies]\n",
        )
        .unwrap();
        fs::write(
            dir.join("crates/adapter-http/Cargo.toml"),
            "[package]\nname = \"adapter-http\"\n[dependencies]\nadapter-db.workspace = true\n",
        )
        .unwrap();
        fs::write(
            dir.join("crates/adapter-db/Cargo.toml"),
            "[package]\nname = \"adapter-db\"\n[dependencies]\n",
        )
        .unwrap();

        let layers = vec!["domain".into(), "adapter".into()];
        let isolated = vec!["adapter".into()];
        let flagged = check_workspace_dag(&dir, &layers, &[], &isolated);
        assert_eq!(flagged.len(), 1);
        assert!(flagged[0].what.contains("sibling 'adapter' crate"));
        assert!(flagged[0].fix.contains("domain-*"));

        let allowed = check_workspace_dag(&dir, &layers, &[], &[]);
        let _ = fs::remove_dir_all(&dir);
        assert!(allowed.is_empty(), "expected no findings, got: {allowed:?}");
    }

    #[test]
    fn crate_order_catches_missing_crate_and_upper_triangular_dsm_entry() {
        let dir = std::env::temp_dir().join(format!("deslop-dsm-order-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("crates/core-a")).unwrap();
        fs::create_dir_all(dir.join("crates/core-b")).unwrap();
        fs::create_dir_all(dir.join("crates/core-c")).unwrap();

        fs::write(
            dir.join("crates/core-a/Cargo.toml"),
            "[package]\nname = \"core-a\"\n[dependencies]\ncore-b.workspace = true\n",
        )
        .unwrap();
        fs::write(
            dir.join("crates/core-b/Cargo.toml"),
            "[package]\nname = \"core-b\"\n[dependencies]\n",
        )
        .unwrap();
        fs::write(
            dir.join("crates/core-c/Cargo.toml"),
            "[package]\nname = \"core-c\"\n[dependencies]\n",
        )
        .unwrap();

        let crate_order = vec!["core-a".into(), "core-b".into()];
        let findings = check_workspace_dag(&dir, &[], &crate_order, &[]);
        assert!(
            findings
                .iter()
                .any(|f| f.what.contains("missing from `crate_order`") && f.what.contains("core-c")),
            "expected missing-crate finding, got: {findings:?}"
        );
        assert!(
            findings
                .iter()
                .any(|f| f.what.contains("upper-triangular DSM entry")
                    && f.what.contains("core-a")
                    && f.what.contains("core-b")),
            "expected upper-triangular finding, got: {findings:?}"
        );

        let clean_order = vec!["core-b".into(), "core-a".into(), "core-c".into()];
        let clean = check_workspace_dag(&dir, &[], &clean_order, &[]);
        let _ = fs::remove_dir_all(&dir);
        assert!(clean.is_empty(), "expected clean DAG, got: {clean:?}");
    }

    #[test]
    fn dag_catches_renamed_and_target_specific_upward_dependencies() {
        let dir = std::env::temp_dir().join(format!("deslop-dag-alias-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("crates/core-contract")).unwrap();
        fs::create_dir_all(dir.join("crates/pack-rust")).unwrap();
        fs::create_dir_all(dir.join("crates/cli-app")).unwrap();
        fs::write(
            dir.join("Cargo.toml"),
            "[workspace]\nmembers = [\"crates/*\"]\n",
        )
        .unwrap();
        fs::write(
            dir.join("crates/core-contract/Cargo.toml"),
            "[package]\nname = \"core-contract\"\n[dependencies]\nalias = { package = \"cli-app\", path = \"../cli-app\" }\n",
        )
        .unwrap();
        fs::write(
            dir.join("crates/pack-rust/Cargo.toml"),
            "[package]\nname = \"pack-rust\"\n[target.'cfg(unix)'.dependencies]\ncli-app = { path = \"../cli-app\" }\n",
        )
        .unwrap();
        fs::write(
            dir.join("crates/cli-app/Cargo.toml"),
            "[package]\nname = \"cli-app\"\n",
        )
        .unwrap();

        let order = vec!["core-contract".into(), "pack-rust".into(), "cli-app".into()];
        let findings = check_workspace_dag(
            &dir,
            &["core".into(), "pack".into(), "cli".into()],
            &order,
            &["pack".into()],
        );
        let _ = fs::remove_dir_all(&dir);

        assert!(
            findings
                .iter()
                .any(|f| f.file.contains("core-contract") && f.what.contains("cli-app")),
            "expected renamed package dep finding, got: {findings:?}"
        );
        assert!(
            findings
                .iter()
                .any(|f| f.file.contains("pack-rust") && f.what.contains("cli-app")),
            "expected target-specific dep finding, got: {findings:?}"
        );
    }

    #[test]
    fn dag_allows_downward_pack_and_cli_edges_and_detects_cycles() {
        let dir = std::env::temp_dir().join(format!("deslop-dag-cycles-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("crates/core-a")).unwrap();
        fs::create_dir_all(dir.join("crates/pack-a")).unwrap();
        fs::create_dir_all(dir.join("crates/cli-a")).unwrap();

        fs::write(
            dir.join("crates/core-a/Cargo.toml"),
            "[package]\nname = \"core-a\"\n[dependencies]\n",
        )
        .unwrap();
        fs::write(
            dir.join("crates/pack-a/Cargo.toml"),
            "[package]\nname = \"pack-a\"\n[dependencies]\ncore-a.workspace = true\n",
        )
        .unwrap();
        fs::write(
            dir.join("crates/cli-a/Cargo.toml"),
            "[package]\nname = \"cli-a\"\n[dependencies]\npack-a.workspace = true\n",
        )
        .unwrap();

        let layers = vec!["core".into(), "pack".into(), "cli".into()];
        let clean = check_workspace_dag(&dir, &layers, &[], &["pack".into()]);
        assert!(clean.is_empty(), "expected clean DAG, got: {clean:?}");

        fs::write(
            dir.join("crates/core-a/Cargo.toml"),
            "[package]\nname = \"core-a\"\n[dependencies]\ncli-a.workspace = true\n",
        )
        .unwrap();
        let cyclic = check_workspace_dag(&dir, &[], &[], &[]);
        let _ = fs::remove_dir_all(&dir);

        assert_eq!(cyclic.len(), 1);
        assert!(cyclic[0].what.contains("cycle"), "got: {:?}", cyclic[0]);
        assert!(
            cyclic[0]
                .what
                .contains("cli-a -> pack-a -> core-a -> cli-a"),
            "expected full cycle path, got: {:?}",
            cyclic[0]
        );
    }
}
