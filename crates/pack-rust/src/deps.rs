//! Single-pass `Cargo.lock` and workspace feature analyzer.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use core_scanner::dsm::workspace_member_dirs;
use serde::Deserialize;
use serde_json::{Map, Value, json};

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
        let pair_array = |items: Vec<(String, String)>| -> Value {
            Value::Array(
                items
                    .into_iter()
                    .map(|(name, version)| json!({ "name": name, "version": version }))
                    .collect(),
            )
        };
        let mut obj = Map::new();
        obj.insert("total_packages".to_string(), json!(self.total_packages));
        obj.insert("duplicate_crates".to_string(), json!(self.duplicate_crates));
        obj.insert(
            "native_tls_crates".to_string(),
            pair_array(self.native_tls_crates),
        );
        obj.insert("git_crates".to_string(), pair_array(self.git_crates));
        obj.insert(
            "declared_features".to_string(),
            json!(self.declared_features),
        );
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
    let mut rep = parse_cargo_lock_strict(&raw)?;
    rep.declared_features = collect_workspace_features(root);
    Ok(rep)
}

#[derive(Deserialize)]
struct LockDoc {
    #[serde(default)]
    package: Vec<LockPkg>,
}

#[derive(Deserialize)]
struct LockPkg {
    name: String,
    version: String,
    source: Option<String>,
}

#[derive(Deserialize)]
struct FeatureManifestDoc {
    package: Option<FeaturePkg>,
    features: Option<BTreeMap<String, toml::Value>>,
}

#[derive(Deserialize)]
struct FeaturePkg {
    name: Option<String>,
}

/// Pure parser for `Cargo.lock` (v3/v4) backed by `toml`.
#[must_use]
pub fn parse_cargo_lock_text(raw: &str) -> CargoDepsReport {
    parse_cargo_lock_strict(raw).unwrap_or_default()
}

fn parse_cargo_lock_strict(raw: &str) -> Result<CargoDepsReport, String> {
    let doc = toml::from_str::<LockDoc>(raw).map_err(|err| {
        format!(
            "Invalid Cargo.lock TOML syntax: {err}. Regenerate it with `cargo generate-lockfile` or resolve conflict markers."
        )
    })?;
    let mut versions_by_name: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut git_crates = Vec::new();
    let total_packages = doc.package.len();

    for pkg in doc.package {
        if pkg.source.as_deref().is_some_and(|s| s.starts_with("git+")) {
            git_crates.push((pkg.name.clone(), pkg.version.clone()));
        }
        versions_by_name
            .entry(pkg.name)
            .or_default()
            .insert(pkg.version);
    }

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

    Ok(CargoDepsReport {
        total_packages,
        duplicate_crates,
        native_tls_crates,
        git_crates,
        declared_features: BTreeMap::new(),
    })
}

fn collect_workspace_features(root: &Path) -> BTreeMap<String, Vec<String>> {
    let mut out = BTreeMap::new();
    let mut candidates = vec![root.join("Cargo.toml")];
    for dir in workspace_member_dirs(root) {
        candidates.push(dir.join("Cargo.toml"));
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
    let parsed = toml::from_str::<FeatureManifestDoc>(raw).ok()?;
    let name = parsed.package?.name?;
    let feats: Vec<String> = parsed.features.unwrap_or_default().into_keys().collect();
    Some((name, feats))
}

pub(crate) fn parse_semver_key(version: &str) -> (u64, u64, u64, String) {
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

    #[test]
    fn analyze_cargo_lock_fails_closed_on_corrupted_toml() {
        let dir = std::env::temp_dir().join(format!("deslop-deps-bad-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("Cargo.lock"), "[[package]\nbroken = [unterminated").unwrap();

        let err = analyze_cargo_lock(&dir).unwrap_err();
        let _ = fs::remove_dir_all(&dir);
        assert!(err.contains("Invalid Cargo.lock"), "got: {err}");
    }
}
