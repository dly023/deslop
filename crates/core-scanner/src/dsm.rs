//! Workspace crate Dependency Structure Matrix (DSM), topological ordering, and coupling metrics.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use core_io::normalize_rel_path;
use serde::Deserialize;
use serde_json::{Value, json};

/// Metadata for a single workspace crate extracted from its `Cargo.toml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrateNode {
    /// Workspace-relative manifest path (`crates/<dir>/Cargo.toml`).
    pub rel_manifest: String,
    /// Declared dependencies `(crate_name, line_number)`.
    pub deps: Vec<(String, usize)>,
}

/// Directed workspace crate dependency graph keyed by package name.
pub type WorkspaceGraph = BTreeMap<String, CrateNode>;

/// Coupling and instability metrics for a single workspace crate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrateMetrics {
    /// Crate package name.
    pub name: String,
    /// Afferent coupling ($C_a$): number of workspace crates depending on this crate.
    pub fan_in: usize,
    /// Efferent coupling ($C_e$): number of workspace crates this crate depends on.
    pub fan_out: usize,
    /// Instability metric in thousandths (`Ce * 1000 / (Ca + Ce)`, or `0` when isolated).
    pub instability_milli: u32,
}

/// Complete lower-triangular DSM report for the workspace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DsmReport {
    /// Ordered crate list (row and column headers).
    pub order: Vec<String>,
    /// Adjacency matrix where `matrix[i][j]` is true if crate `order[i]` depends on `order[j]`.
    pub matrix: Vec<Vec<bool>>,
    /// Any edges `(from_crate, to_crate)` appearing on or above the diagonal (`j >= i`).
    pub upper_violations: Vec<(String, String)>,
    /// Per-crate coupling metrics in `order`.
    pub metrics: Vec<CrateMetrics>,
}

impl DsmReport {
    /// Renders an ASCII Dependency Structure Matrix, violation list, and coupling metrics table.
    #[must_use]
    pub fn render_human(&self) -> String {
        let mut out =
            String::from("=== Workspace Dependency Structure Matrix (row depends on col) ===\n");
        let name_width = self
            .order
            .iter()
            .map(String::len)
            .max()
            .unwrap_or(10)
            .max(10);
        let _ = write!(out, "{:>width$}   ", "", width = name_width + 3);
        for idx in 0..self.order.len() {
            let _ = write!(out, " {idx:>2}");
        }
        out.push('\n');

        for (i, name) in self.order.iter().enumerate() {
            let _ = write!(out, "{i:>2} {name:<width$} ", width = name_width);
            for (j, &has_edge) in self.matrix[i].iter().enumerate() {
                if i == j {
                    out.push_str("  .");
                } else if has_edge {
                    out.push_str("  X");
                } else {
                    out.push_str("   ");
                }
            }
            out.push('\n');
        }

        if self.upper_violations.is_empty() {
            out.push_str("\nUpper-triangular violations: 0 (strict lower-triangular DAG)\n");
        } else {
            let _ = writeln!(
                out,
                "\nUpper-triangular violations ({}):",
                self.upper_violations.len()
            );
            for (from, to) in &self.upper_violations {
                let _ = writeln!(out, "  - {from} -> {to}");
            }
        }

        out.push_str("\n=== Crate Coupling Metrics ===\n");
        for m in &self.metrics {
            let inst_whole = m.instability_milli / 1000;
            let inst_frac = (m.instability_milli % 1000) / 10;
            let _ = writeln!(
                out,
                "  {:<width$}  Ca={:>2}  Ce={:>2}  I={inst_whole}.{inst_frac:02}",
                m.name,
                m.fan_in,
                m.fan_out,
                width = name_width
            );
        }
        out
    }

    /// Serializes this DSM report into a typed JSON object.
    #[must_use]
    pub fn to_json_value(&self) -> Value {
        let violations: Vec<Value> = self
            .upper_violations
            .iter()
            .map(|(from, to)| json!({ "from": from, "to": to }))
            .collect();
        let metrics: Vec<Value> = self
            .metrics
            .iter()
            .map(|m| {
                json!({
                    "name": m.name,
                    "fan_in": m.fan_in,
                    "fan_out": m.fan_out,
                    "instability_milli": m.instability_milli,
                })
            })
            .collect();
        json!({
            "order": self.order,
            "matrix": self.matrix,
            "upper_violations": violations,
            "metrics": metrics,
        })
    }
}

/// Discovers Cargo workspace member directories (honoring `[workspace].members` and `exclude`,
/// falling back to `crates/*` when no root workspace table is declared).
#[must_use]
pub fn workspace_member_dirs(root: &Path) -> Vec<PathBuf> {
    let root_manifest = root.join("Cargo.toml");
    if let Ok(raw) = fs::read_to_string(&root_manifest)
        && let Ok(parsed) = toml::from_str::<RootWorkspaceDoc>(&raw)
        && let Some(ws) = parsed.workspace
        && !ws.members.is_empty()
    {
        let mut excluded = BTreeSet::new();
        for pat in &ws.exclude {
            for p in expand_member_pattern(root, pat) {
                excluded.insert(p);
            }
        }
        let mut out = Vec::new();
        let mut seen = BTreeSet::new();
        for pat in &ws.members {
            for dir in expand_member_pattern(root, pat) {
                if !excluded.contains(&dir)
                    && dir.join("Cargo.toml").is_file()
                    && seen.insert(dir.clone())
                {
                    out.push(dir);
                }
            }
        }
        out.sort();
        return out;
    }

    let crates_dir = root.join("crates");
    let mut dirs = Vec::new();
    if let Ok(entries) = fs::read_dir(&crates_dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.join("Cargo.toml").is_file() {
                dirs.push(p);
            }
        }
    }
    dirs.sort();
    dirs
}

fn expand_member_pattern(root: &Path, pattern: &str) -> Vec<PathBuf> {
    let clean = pattern.trim().trim_end_matches('/');
    if clean.is_empty() {
        return Vec::new();
    }
    if let Some(prefix) = clean.strip_suffix("/*") {
        let base = if prefix.is_empty() {
            root.to_path_buf()
        } else {
            root.join(prefix)
        };
        let mut dirs = Vec::new();
        if let Ok(entries) = fs::read_dir(base) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_dir() {
                    dirs.push(p);
                }
            }
        }
        return dirs;
    }
    if clean == "*" {
        return expand_member_pattern(root, "/*");
    }
    vec![root.join(clean)]
}

/// Loads all workspace crates (via `[workspace].members` or `crates/*/Cargo.toml`) into a `WorkspaceGraph`.
#[must_use]
pub fn load_workspace_graph(root: &Path) -> WorkspaceGraph {
    let mut graph = BTreeMap::new();
    for dir in workspace_member_dirs(root) {
        let cargo_toml = dir.join("Cargo.toml");
        let Ok(raw) = fs::read_to_string(&cargo_toml) else {
            continue;
        };
        let Ok(mut parsed) = toml::from_str::<CrateManifestDoc>(&raw) else {
            continue;
        };
        let Some(pkg_name) = parsed.package.take().and_then(|p| p.name) else {
            continue;
        };
        let rel = normalize_rel_path(root, &cargo_toml).unwrap_or_else(|| {
            format!(
                "crates/{}/Cargo.toml",
                dir.file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or(&pkg_name)
            )
        });
        let deps = extract_dep_lines(&raw, parsed);
        graph.insert(
            pkg_name,
            CrateNode {
                rel_manifest: rel,
                deps,
            },
        );
    }
    graph
}

#[derive(Deserialize)]
struct RootWorkspaceDoc {
    workspace: Option<WorkspaceSection>,
}

#[derive(Deserialize)]
struct WorkspaceSection {
    #[serde(default)]
    members: Vec<String>,
    #[serde(default)]
    exclude: Vec<String>,
}

#[derive(Deserialize, Default)]
struct TargetDepsDoc {
    #[serde(default)]
    dependencies: BTreeMap<String, toml::Value>,
    #[serde(rename = "dev-dependencies", default)]
    dev_dependencies: BTreeMap<String, toml::Value>,
    #[serde(rename = "build-dependencies", default)]
    build_dependencies: BTreeMap<String, toml::Value>,
}

#[derive(Deserialize)]
struct CrateManifestDoc {
    package: Option<PackageNameDoc>,
    #[serde(default)]
    dependencies: BTreeMap<String, toml::Value>,
    #[serde(rename = "dev-dependencies", default)]
    dev_dependencies: BTreeMap<String, toml::Value>,
    #[serde(rename = "build-dependencies", default)]
    build_dependencies: BTreeMap<String, toml::Value>,
    #[serde(default)]
    target: BTreeMap<String, TargetDepsDoc>,
}

#[derive(Deserialize)]
struct PackageNameDoc {
    name: Option<String>,
}

fn extract_dep_lines(raw: &str, doc: CrateManifestDoc) -> Vec<(String, usize)> {
    let lines: Vec<&str> = raw.lines().collect();
    let mut out = Vec::new();
    let mut push_table = |table: BTreeMap<String, toml::Value>| {
        for (key, val) in table {
            let real_name = val
                .get("package")
                .and_then(toml::Value::as_str)
                .unwrap_or(&key);
            let line_no = find_dep_line(&lines, &key);
            out.push((real_name.to_string(), line_no));
        }
    };
    push_table(doc.dependencies);
    push_table(doc.dev_dependencies);
    push_table(doc.build_dependencies);
    for target_doc in doc.target.into_values() {
        push_table(target_doc.dependencies);
        push_table(target_doc.dev_dependencies);
        push_table(target_doc.build_dependencies);
    }
    out
}

fn find_dep_line(lines: &[&str], dep_name: &str) -> usize {
    for (idx, raw_line) in lines.iter().enumerate() {
        let clean = raw_line.split('#').next().unwrap_or("").trim();
        if let Some(rest) = clean.strip_prefix(dep_name) {
            let after = rest.trim_start();
            if after.starts_with('=') || after.starts_with('.') {
                return idx + 1;
            }
        }
    }
    1
}

/// Builds a DSM matrix and coupling report from `graph` using `crate_order` or topological sorting.
#[must_use]
pub fn build_dsm(
    graph: &WorkspaceGraph,
    crate_order: &[String],
    layer_order: &[String],
) -> DsmReport {
    let order = compute_order(graph, crate_order, layer_order);
    let idx_map: BTreeMap<&str, usize> = order
        .iter()
        .enumerate()
        .map(|(i, name)| (name.as_str(), i))
        .collect();

    let n = order.len();
    let mut matrix = vec![vec![false; n]; n];
    let mut upper_violations = Vec::new();
    let mut fan_in = vec![0usize; n];
    let mut fan_out = vec![0usize; n];

    for (i, name) in order.iter().enumerate() {
        let Some(node) = graph.get(name) else {
            continue;
        };
        let mut seen_deps = BTreeSet::new();
        for (dep, _) in &node.deps {
            if let Some(&j) = idx_map.get(dep.as_str())
                && seen_deps.insert(j)
            {
                matrix[i][j] = true;
                if j >= i {
                    upper_violations.push((name.to_string(), dep.to_string()));
                }
                if i != j {
                    fan_out[i] += 1;
                    fan_in[j] += 1;
                }
            }
        }
    }

    let metrics = order
        .iter()
        .enumerate()
        .map(|(i, name)| {
            let ca = fan_in[i];
            let ce = fan_out[i];
            let denom = ca.saturating_add(ce);
            let instability_milli = ce
                .saturating_mul(1000)
                .checked_div(denom)
                .and_then(|v| u32::try_from(v).ok())
                .unwrap_or(0);
            CrateMetrics {
                name: name.to_string(),
                fan_in: ca,
                fan_out: ce,
                instability_milli,
            }
        })
        .collect();

    DsmReport {
        order,
        matrix,
        upper_violations,
        metrics,
    }
}

fn compute_order(
    graph: &WorkspaceGraph,
    crate_order: &[String],
    layer_order: &[String],
) -> Vec<String> {
    if !crate_order.is_empty() {
        let mut order = Vec::new();
        let mut seen = BTreeSet::new();
        for item in crate_order {
            if graph.contains_key(item) && seen.insert(item.as_str()) {
                order.push(item.to_string());
            }
        }
        for name in graph.keys() {
            if seen.insert(name.as_str()) {
                order.push(name.to_string());
            }
        }
        return order;
    }

    let layer_rank = |name: &str| -> usize {
        let prefix = name.split('-').next().unwrap_or("");
        layer_order
            .iter()
            .position(|l| l == prefix)
            .unwrap_or(usize::MAX)
    };

    let mut out_deps: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    let mut rev_dependents: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for (name, node) in graph {
        let mut deps = BTreeSet::new();
        for (dep, _) in &node.deps {
            if let Some((dep_key, _)) = graph.get_key_value(dep.as_str())
                && dep_key != name
            {
                deps.insert(dep_key.as_str());
            }
        }
        let list: Vec<&str> = deps.into_iter().collect();
        for &d in &list {
            rev_dependents.entry(d).or_default().push(name.as_str());
        }
        out_deps.insert(name.as_str(), list);
    }

    let mut rem_deg: BTreeMap<&str, usize> = out_deps.iter().map(|(&k, v)| (k, v.len())).collect();
    let mut ready: BTreeSet<(usize, &str)> = rem_deg
        .iter()
        .filter(|(_, deg)| **deg == 0)
        .map(|(&name, _)| (layer_rank(name), name))
        .collect();

    let mut order = Vec::with_capacity(graph.len());
    let mut placed = BTreeSet::new();
    while let Some((_, name)) = ready.pop_first() {
        if !placed.insert(name) {
            continue;
        }
        order.push(name.to_string());
        if let Some(users) = rev_dependents.get(name) {
            for &user in users {
                if let Some(deg) = rem_deg.get_mut(user) {
                    *deg = deg.saturating_sub(1);
                    if *deg == 0 {
                        ready.insert((layer_rank(user), user));
                    }
                }
            }
        }
    }

    let mut remaining: Vec<(usize, &str)> = graph
        .keys()
        .filter(|k| !placed.contains(k.as_str()))
        .map(|k| (layer_rank(k), k.as_str()))
        .collect();
    remaining.sort();
    for (_, name) in remaining {
        order.push(name.to_string());
    }
    order
}
