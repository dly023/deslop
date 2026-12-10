//! Zero-dependency single-pass `Cargo.lock` and workspace feature analyzer.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use core_contract::json::{Value, int_from_usize};

/// Report generated from `<root>/Cargo.lock` and workspace `Cargo.toml` manifests.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CargoDepsReport {
    /// Total resolved `[[package]]` entries in `Cargo.lock`.
    pub total_packages: usize,
    /// Crates appearing with >= 2 distinct versions, ordered by crate name then semver.
    pub duplicate_crates: BTreeMap<String, Vec<String>>,
    /// Detected native OpenSSL / native-tls crates that complicate cross-platform builds.
    pub native_tls_crates: Vec<(String, String)>,
    /// Packages resolved from `git+...` sources instead of crates.io registry.
    pub git_crates: Vec<(String, String)>,
    /// Workspace crate names mapped to declared `[features]` keys.
    pub declared_features: BTreeMap<String, Vec<String>>,
}

impl CargoDepsReport {
    /// Serializes this dependency audit into a typed JSON object.
    #[must_use]
    pub fn into_json_value(self) -> Value {
        let mut dups = BTreeMap::new();
        for (name, vers) in self.duplicate_crates {
            dups.insert(
                name,
                Value::Array(vers.into_iter().map(Value::Str).collect()),
            );
        }
        let pair_array = |items: Vec<(String, String)>| -> Value {
            Value::Array(
                items
                    .into_iter()
                    .map(|(name, version)| {
                        let mut m = BTreeMap::new();
                        m.insert("name".to_string(), Value::Str(name));
                        m.insert("version".to_string(), Value::Str(version));
                        Value::Object(m)
                    })
                    .collect(),
            )
        };
        let mut feat_map = BTreeMap::new();
        for (crate_name, feats) in self.declared_features {
            feat_map.insert(
                crate_name,
                Value::Array(feats.into_iter().map(Value::Str).collect()),
            );
        }
        let mut obj = BTreeMap::new();
        obj.insert(
            "total_packages".to_string(),
            int_from_usize(self.total_packages),
        );
        obj.insert("duplicate_crates".to_string(), Value::Object(dups));
        obj.insert(
            "native_tls_crates".to_string(),
            pair_array(self.native_tls_crates),
        );
        obj.insert("git_crates".to_string(), pair_array(self.git_crates));
        obj.insert("declared_features".to_string(), Value::Object(feat_map));
        Value::Object(obj)
    }

    /// Renders this dependency audit as human-readable terminal text.
    #[must_use]
    pub fn render_human(&self) -> String {
        let mut out = format!(
            "=== Cargo.lock Dependency Audit ({} packages) ===\n",
            self.total_packages
        );
        if self.duplicate_crates.is_empty() {
            out.push_str("  Duplicate versions: none\n");
        } else {
            for (name, vers) in &self.duplicate_crates {
                out.push_str(&format!("  [DUP] {name}: {}\n", vers.join(", ")));
            }
        }
        for (name, ver) in &self.native_tls_crates {
            out.push_str(&format!(
                "  [TLS] {name} {ver} (native C TLS/OpenSSL dependency)\n"
            ));
        }
        for (name, ver) in &self.git_crates {
            out.push_str(&format!(
                "  [GIT] {name} {ver} (resolved from git+ source)\n"
            ));
        }
        if !self.declared_features.is_empty() {
            out.push_str("  Workspace features:\n");
            for (crate_name, feats) in &self.declared_features {
                out.push_str(&format!("    {crate_name}: {}\n", feats.join(", ")));
            }
        }
        out
    }
}

/// Parses `<root>/Cargo.lock` and workspace `Cargo.toml` files.
///
/// # Errors
/// Returns a self-explanatory message if `Cargo.lock` is missing or unreadable.
pub fn analyze_cargo_lock(root: &Path) -> Result<CargoDepsReport, String> {
    let lock_path = root.join("Cargo.lock");
    if !lock_path.is_file() {
        return Err(format!(
            "No 'Cargo.lock' found at '{}'. Run `cargo generate-lockfile` or `cargo check` first.",
            lock_path.display()
        ));
    }
    let raw = fs::read_to_string(&lock_path).map_err(|err| {
        format!(
            "Could not read '{}': {err}. Fix file permissions and retry.",
            lock_path.display()
        )
    })?;
    let mut rep = parse_cargo_lock_text(&raw);
    rep.declared_features = collect_workspace_features(root);
    Ok(rep)
}

/// Pure text parser for `Cargo.lock` (v3/v4).
#[must_use]
pub fn parse_cargo_lock_text(raw: &str) -> CargoDepsReport {
    let mut versions_by_name: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut git_crates = Vec::new();
    let mut total_packages = 0usize;
    let mut current_name: Option<String> = None;
    let mut current_version: Option<String> = None;
    let mut current_source: Option<String> = None;

    let flush = |name_opt: &mut Option<String>,
                 ver_opt: &mut Option<String>,
                 src_opt: &mut Option<String>,
                 total: &mut usize,
                 map: &mut BTreeMap<String, BTreeSet<String>>,
                 git_out: &mut Vec<(String, String)>| {
        let src = src_opt.take();
        if let (Some(name), Some(ver)) = (name_opt.take(), ver_opt.take()) {
            *total += 1;
            if src.as_deref().is_some_and(|s| s.starts_with("git+")) {
                git_out.push((name.clone(), ver.clone()));
            }
            map.entry(name).or_default().insert(ver);
        } else {
            *name_opt = None;
            *ver_opt = None;
        }
    };

    for raw_line in raw.lines() {
        let line = raw_line.trim();
        if line == "[[package]]" {
            flush(
                &mut current_name,
                &mut current_version,
                &mut current_source,
                &mut total_packages,
                &mut versions_by_name,
                &mut git_crates,
            );
            continue;
        }
        if let Some((lhs, rhs)) = line.split_once('=') {
            let key = lhs.trim();
            let val = rhs.trim().trim_matches('"').to_string();
            if key == "name" {
                current_name = Some(val);
            } else if key == "version" {
                current_version = Some(val);
            } else if key == "source" {
                current_source = Some(val);
            }
        }
    }
    flush(
        &mut current_name,
        &mut current_version,
        &mut current_source,
        &mut total_packages,
        &mut versions_by_name,
        &mut git_crates,
    );

    let mut duplicate_crates = BTreeMap::new();
    let mut native_tls_crates = Vec::new();

    for (name, versions) in versions_by_name {
        if matches!(name.as_str(), "openssl" | "openssl-sys" | "native-tls") {
            for v in &versions {
                native_tls_crates.push((name.clone(), v.clone()));
            }
        }
        if versions.len() > 1 {
            let mut sorted: Vec<String> = versions.into_iter().collect();
            sorted.sort_by_key(|a| parse_semver_key(a));
            duplicate_crates.insert(name, sorted);
        }
    }

    CargoDepsReport {
        total_packages,
        duplicate_crates,
        native_tls_crates,
        git_crates,
        declared_features: BTreeMap::new(),
    }
}

fn collect_workspace_features(root: &Path) -> BTreeMap<String, Vec<String>> {
    let mut out = BTreeMap::new();
    let mut candidates = vec![root.join("Cargo.toml")];
    if let Ok(entries) = fs::read_dir(root.join("crates")) {
        for entry in entries.flatten() {
            let m = entry.path().join("Cargo.toml");
            if m.is_file() {
                candidates.push(m);
            }
        }
    }
    for manifest in candidates {
        let Ok(raw) = fs::read_to_string(&manifest) else {
            continue;
        };
        if let Some((name, feats)) = parse_manifest_features(&raw)
            && !feats.is_empty()
        {
            out.insert(name, feats);
        }
    }
    out
}

fn parse_manifest_features(raw: &str) -> Option<(String, Vec<String>)> {
    let mut section = String::new();
    let mut pkg_name: Option<String> = None;
    let mut feats = Vec::new();
    for raw_line in raw.lines() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            section = line[1..line.len() - 1].trim().to_string();
            continue;
        }
        if let Some((lhs, rhs)) = line.split_once('=') {
            let key = lhs.trim();
            if section == "package" && key == "name" {
                pkg_name = Some(rhs.trim().trim_matches('"').to_string());
            } else if section == "features" {
                feats.push(key.to_string());
            }
        }
    }
    feats.sort();
    pkg_name.map(|n| (n, feats))
}

fn parse_semver_key(version: &str) -> (u64, u64, u64, String) {
    let (core, pre) = version.split_once('-').unwrap_or((version, ""));
    let mut nums = core.split('.');
    let major = nums.next().and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
    let minor = nums.next().and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
    let patch = nums.next().and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
    (major, minor, patch, pre.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_duplicates_sorted_by_numeric_semver_and_native_tls() {
        let lock = r#"
version = 4

[[package]]
name = "syn"
version = "1.0.109"

[[package]]
name = "syn"
version = "2.0.90"

[[package]]
name = "syn"
version = "2.0.9"

[[package]]
name = "openssl-sys"
version = "0.9.104"
"#;
        let report = parse_cargo_lock_text(lock);
        assert_eq!(report.total_packages, 4);
        assert_eq!(
            report.duplicate_crates.get("syn"),
            Some(&vec![
                "1.0.109".to_string(),
                "2.0.9".to_string(),
                "2.0.90".to_string(),
            ])
        );
        assert_eq!(
            report.native_tls_crates,
            vec![("openssl-sys".to_string(), "0.9.104".to_string())]
        );
    }
}
