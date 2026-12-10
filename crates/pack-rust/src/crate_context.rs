//! Offline dynamic crate-context generator derived from `Cargo.toml` and `Cargo.lock`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use core_contract::fs_util::atomic_write;
use core_contract::json::{Value, int_from_usize};

pub use crate::crate_guides::EcosystemGuide;
use crate::crate_guides::match_ecosystem_guides;
use crate::local_api::{LocalCrateApi, inspect_local_crate};

/// Metadata for a single workspace or standalone crate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceCrateInfo {
    /// Cargo package name.
    pub name: String,
    /// Relative path to crate directory (e.g. `.` or `crates/pack-rust`).
    pub rel_dir: String,
    /// `lib`, `bin`, or `lib+bin`.
    pub kind: &'static str,
    /// Declared `[features]` keys.
    pub features: Vec<String>,
}

/// Complete offline crate-context report for a Rust project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrateContextReport {
    /// Detected Rust edition (`2024`, `2021`, etc.).
    pub edition: Option<String>,
    /// Detected minimum supported Rust version (`rust-version`).
    pub rust_version: Option<String>,
    /// Discovered workspace or root packages.
    pub workspace_crates: Vec<WorkspaceCrateInfo>,
    /// Direct dependencies mapped to resolved `Cargo.lock` version (or manifest spec if unlocked).
    pub direct_deps: BTreeMap<String, Option<String>>,
    /// Matched ecosystem guidance cards.
    pub matched_guides: Vec<EcosystemGuide>,
    /// Rendered Markdown summary suitable for agent context injection.
    pub markdown: String,
}

impl CrateContextReport {
    /// Serializes this crate-context report into a typed JSON object.
    #[must_use]
    pub fn to_json_value(&self, written_path: Option<&Path>) -> Value {
        let mut m = BTreeMap::new();
        if let Some(ref ed) = self.edition {
            m.insert("edition".to_string(), Value::Str(ed.clone()));
        }
        if let Some(ref msrv) = self.rust_version {
            m.insert("rust_version".to_string(), Value::Str(msrv.clone()));
        }
        m.insert(
            "direct_dep_count".to_string(),
            int_from_usize(self.direct_deps.len()),
        );
        m.insert(
            "matched_families".to_string(),
            Value::Array(
                self.matched_guides
                    .iter()
                    .map(|g| Value::Str(g.family.to_string()))
                    .collect(),
            ),
        );
        if let Some(p) = written_path {
            m.insert(
                "written_path".to_string(),
                Value::Str(p.display().to_string()),
            );
        }
        m.insert("markdown".to_string(), Value::Str(self.markdown.clone()));
        Value::Object(m)
    }
}

/// Inspects a single workspace or locally cached dependency crate's real `pub` API offline.
///
/// # Errors
/// Returns a clear diagnostic if `crate_name` is invalid or absent from workspace and `$CARGO_HOME`.
pub fn inspect_crate_surface(root: &Path, crate_name: &str) -> Result<LocalCrateApi, String> {
    let lock_versions = read_lock_versions(&root.join("Cargo.lock"));
    let locked_ver = lock_versions
        .get(crate_name)
        .and_then(|v| v.first().map(String::as_str));
    inspect_local_crate(root, crate_name, locked_ver)
}

/// Builds a pure-offline `CrateContextReport` by inspecting `Cargo.toml` manifests and `Cargo.lock`.
///
/// # Errors
/// Returns a self-explanatory message if `<root>/Cargo.toml` is missing or unreadable.
pub fn build_crate_context(root: &Path) -> Result<CrateContextReport, String> {
    let root_manifest = root.join("Cargo.toml");
    if !root_manifest.is_file() {
        return Err(format!(
            "No 'Cargo.toml' found at '{}'. Run `deslop ai crate-context --cwd <rust-repo>` inside a Rust crate or workspace.",
            root_manifest.display()
        ));
    }
    let manifests = discover_manifests(root, &root_manifest);
    let mut edition: Option<String> = None;
    let mut rust_version: Option<String> = None;
    let mut workspace_crates = Vec::new();
    let mut raw_deps: BTreeMap<String, Option<String>> = BTreeMap::new();

    for manifest_path in &manifests {
        let Ok(raw) = fs::read_to_string(manifest_path) else {
            continue;
        };
        let parsed = parse_manifest_summary(&raw);
        if edition.is_none() {
            edition = parsed.edition;
        }
        if rust_version.is_none() {
            rust_version = parsed.rust_version;
        }
        if let Some(pkg_name) = parsed.package_name {
            let crate_dir = manifest_path.parent().unwrap_or(root);
            let rel_dir = crate_dir
                .strip_prefix(root)
                .ok()
                .and_then(|p| p.to_str())
                .filter(|s| !s.is_empty())
                .unwrap_or(".")
                .to_string();
            let has_lib = crate_dir.join("src/lib.rs").is_file() || parsed.has_lib_section;
            let has_bin = crate_dir.join("src/main.rs").is_file()
                || crate_dir.join("src/bin").is_dir()
                || parsed.has_bin_section;
            let kind = match (has_lib, has_bin) {
                (true, true) => "lib+bin",
                (true, false) => "lib",
                (false, true) => "bin",
                (false, false) => "package",
            };
            workspace_crates.push(WorkspaceCrateInfo {
                name: pkg_name,
                rel_dir,
                kind,
                features: parsed.features,
            });
        }
        for (dep, ver) in parsed.deps {
            raw_deps.entry(dep).or_insert(ver);
        }
    }

    let lock_versions = read_lock_versions(&root.join("Cargo.lock"));
    let workspace_names: BTreeSet<&str> =
        workspace_crates.iter().map(|c| c.name.as_str()).collect();
    let mut direct_deps = BTreeMap::new();
    for (dep, manifest_ver) in raw_deps {
        if workspace_names.contains(dep.as_str()) {
            continue;
        }
        let resolved = lock_versions
            .get(&dep)
            .and_then(|vers| vers.first().cloned())
            .or(manifest_ver);
        direct_deps.insert(dep, resolved);
    }

    let matched_guides = match_ecosystem_guides(&direct_deps);
    let markdown = render_markdown(
        edition.as_deref(),
        rust_version.as_deref(),
        &workspace_crates,
        &direct_deps,
        &matched_guides,
    );

    Ok(CrateContextReport {
        edition,
        rust_version,
        workspace_crates,
        direct_deps,
        matched_guides,
        markdown,
    })
}

/// Generates `.deslop/crate-context.md` atomically and returns both report and output path.
///
/// # Errors
/// Returns an error if `Cargo.toml` inspection or atomic write fails.
pub fn write_crate_context(root: &Path) -> Result<(CrateContextReport, PathBuf), String> {
    let report = build_crate_context(root)?;
    let out_path = root.join(".deslop/crate-context.md");
    atomic_write(&out_path, report.markdown.as_bytes()).map_err(|err| {
        format!(
            "Failed writing crate context to '{}': {err}.",
            out_path.display()
        )
    })?;
    Ok((report, out_path))
}

struct ParsedManifest {
    edition: Option<String>,
    rust_version: Option<String>,
    package_name: Option<String>,
    has_lib_section: bool,
    has_bin_section: bool,
    features: Vec<String>,
    deps: Vec<(String, Option<String>)>,
}

fn discover_manifests(root: &Path, root_manifest: &Path) -> Vec<PathBuf> {
    let mut out = vec![root_manifest.to_path_buf()];
    let crates_dir = root.join("crates");
    if let Ok(entries) = fs::read_dir(&crates_dir) {
        let mut subdirs: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path().join("Cargo.toml"))
            .filter(|p| p.is_file())
            .collect();
        subdirs.sort();
        out.extend(subdirs);
    }
    out
}

fn parse_manifest_summary(raw: &str) -> ParsedManifest {
    let mut section = String::new();
    let mut edition = None;
    let mut rust_version = None;
    let mut package_name = None;
    let mut has_lib_section = false;
    let mut has_bin_section = false;
    let mut features = Vec::new();
    let mut deps = Vec::new();

    for raw_line in raw.lines() {
        let clean = raw_line.split('#').next().unwrap_or("").trim();
        if clean.is_empty() {
            continue;
        }
        if clean.starts_with('[') && clean.ends_with(']') {
            section = clean
                .trim_start_matches('[')
                .trim_end_matches(']')
                .trim()
                .to_string();
            if section == "lib" {
                has_lib_section = true;
            } else if section == "bin" {
                has_bin_section = true;
            }
            continue;
        }
        let Some((lhs, rhs)) = clean.split_once('=') else {
            continue;
        };
        let key = lhs.trim();
        let val = rhs.trim();
        let unquoted = val.trim_matches('"').trim_matches('\'').to_string();

        if matches!(section.as_str(), "package" | "workspace.package") {
            match key {
                "edition" if edition.is_none() => edition = Some(unquoted),
                "rust-version" if rust_version.is_none() => rust_version = Some(unquoted),
                "name" if section == "package" => package_name = Some(unquoted),
                _ => {}
            }
        } else if section == "features" {
            features.push(key.to_string());
        } else if is_dep_section(&section) {
            if let Some(sub) = dep_subtable_name(&section) {
                let ver = if key == "version" {
                    Some(unquoted)
                } else {
                    None
                };
                deps.push((sub.to_string(), ver));
            } else if !key.contains('.') {
                let ver = extract_inline_version(val);
                deps.push((key.to_string(), ver));
            }
        }
    }
    features.sort();
    ParsedManifest {
        edition,
        rust_version,
        package_name,
        has_lib_section,
        has_bin_section,
        features,
        deps,
    }
}

fn is_dep_section(section: &str) -> bool {
    matches!(
        section,
        "dependencies" | "dev-dependencies" | "build-dependencies" | "workspace.dependencies"
    ) || section.ends_with(".dependencies")
        || section.starts_with("dependencies.")
        || section.starts_with("dev-dependencies.")
        || section.starts_with("workspace.dependencies.")
}

fn dep_subtable_name(section: &str) -> Option<&str> {
    for prefix in [
        "dependencies.",
        "dev-dependencies.",
        "build-dependencies.",
        "workspace.dependencies.",
    ] {
        if let Some(rest) = section.strip_prefix(prefix) {
            return Some(rest.split('.').next().unwrap_or(rest));
        }
    }
    None
}

fn extract_inline_version(val: &str) -> Option<String> {
    let trimmed = val.trim();
    if trimmed.starts_with('"') && trimmed.ends_with('"') && trimmed.len() >= 2 {
        return Some(trimmed[1..trimmed.len() - 1].to_string());
    }
    if trimmed.starts_with('{') {
        for seg in trimmed.trim_matches(['{', '}']).split(',') {
            if let Some((k, v)) = seg.split_once('=')
                && k.trim() == "version"
            {
                return Some(v.trim().trim_matches('"').trim_matches('\'').to_string());
            }
        }
    }
    None
}

fn read_lock_versions(lock_path: &Path) -> BTreeMap<String, Vec<String>> {
    let mut map: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let Ok(raw) = fs::read_to_string(lock_path) else {
        return map;
    };
    let mut cur_name: Option<String> = None;
    let mut cur_ver: Option<String> = None;
    for raw_line in raw.lines() {
        let line = raw_line.trim();
        if line == "[[package]]" {
            if let (Some(n), Some(v)) = (cur_name.take(), cur_ver.take()) {
                map.entry(n).or_default().push(v);
            }
            cur_name = None;
            cur_ver = None;
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            let val = v.trim().trim_matches('"').to_string();
            if k.trim() == "name" {
                cur_name = Some(val);
            } else if k.trim() == "version" {
                cur_ver = Some(val);
            }
        }
    }
    if let (Some(n), Some(v)) = (cur_name, cur_ver) {
        map.entry(n).or_default().push(v);
    }
    map
}

fn render_markdown(
    edition: Option<&str>,
    rust_version: Option<&str>,
    workspace_crates: &[WorkspaceCrateInfo],
    direct_deps: &BTreeMap<String, Option<String>>,
    matched_guides: &[EcosystemGuide],
) -> String {
    let mut out = String::from("# Project Crate Context\n\n");
    out.push_str(&format!(
        "- **Edition**: {}\n- **MSRV (`rust-version`)**: {}\n",
        edition.unwrap_or("unspecified"),
        rust_version.unwrap_or("unspecified")
    ));
    if !workspace_crates.is_empty() {
        out.push_str("\n## Workspace Crates\n");
        for c in workspace_crates {
            let feat_note = if c.features.is_empty() {
                String::new()
            } else {
                format!(" | features: {}", c.features.join(", "))
            };
            out.push_str(&format!(
                "- `{}` (`{}`, `{}`){feat_note}\n",
                c.name, c.kind, c.rel_dir
            ));
        }
    }
    out.push_str("\n## Direct Dependencies\n");
    if direct_deps.is_empty() {
        out.push_str("- None (zero-dependency pure std workspace)\n");
    } else {
        for (name, ver) in direct_deps {
            let v = ver.as_deref().unwrap_or("workspace/git/path");
            out.push_str(&format!("- `{name}`: `{v}`\n"));
        }
    }
    out.push_str("\n## Ecosystem Guidance & Exemptions\n");
    if matched_guides.is_empty() {
        out.push_str(
            "- Pure `std` project: enforce strict `rust-best-practices` without external framework exemptions.\n",
        );
    } else {
        for g in matched_guides {
            out.push_str(&format!(
                "\n### {} (matched: {})\n{}\n",
                g.family,
                g.matched_crates.join(", "),
                g.rationale
            ));
            for rule in &g.rules {
                out.push_str(&format!("- {rule}\n"));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static CTX_SEQ: AtomicU64 = AtomicU64::new(0);

    #[test]
    fn builds_crate_context_with_ecosystem_guides_and_lock_versions() {
        let id = CTX_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("deslop-ctx-{}-{id}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("src")).unwrap();
        fs::write(
            dir.join("Cargo.toml"),
            r#"
[package]
name = "game_app"
edition = "2024"
rust-version = "1.85"

[dependencies]
bevy = "0.20"
tokio = { version = "1", features = ["sync"] }

[features]
default = []
metrics = []
"#,
        )
        .unwrap();
        fs::write(dir.join("src/lib.rs"), "pub fn init() {}\n").unwrap();
        fs::write(
            dir.join("Cargo.lock"),
            "version = 4\n\n[[package]]\nname = \"bevy\"\nversion = \"0.20.1\"\n\n[[package]]\nname = \"tokio\"\nversion = \"1.43.0\"\n",
        )
        .unwrap();

        let (rep, out_path) = write_crate_context(&dir).unwrap();
        assert_eq!(rep.edition.as_deref(), Some("2024"));
        assert_eq!(rep.rust_version.as_deref(), Some("1.85"));
        assert_eq!(
            rep.direct_deps.get("bevy").and_then(|v| v.as_deref()),
            Some("0.20.1")
        );
        assert!(rep.matched_guides.iter().any(|g| g.family == "bevy"));
        assert!(rep.matched_guides.iter().any(|g| g.family == "tokio"));
        assert!(rep.markdown.contains("B0001"));
        assert!(out_path.is_file());

        let _ = fs::remove_dir_all(&dir);
    }
}
