//! Zero-dependency offline API inspector for workspace crates and `$CARGO_HOME/registry/src`.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

use core_contract::json::{Value, int_from_usize};

const MAX_READ_BYTES: u64 = 256 * 1024;
const MAX_DOC_LINES: usize = 6;
const MAX_PUB_ITEMS: usize = 35;

/// Extracted public API surface for a local workspace or cached registry crate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalCrateApi {
    /// Crate package name.
    pub name: String,
    /// Package version from `Cargo.toml` or `Cargo.lock`.
    pub version: Option<String>,
    /// Filesystem location of the inspected crate root.
    pub source_root: String,
    /// Package description from `Cargo.toml`, if present.
    pub description: Option<String>,
    /// Declared `[features]` keys.
    pub features: Vec<String>,
    /// Top-level `//!` module doc lines from `src/lib.rs` (or `src/main.rs`).
    pub doc_summary: Vec<String>,
    /// Top-level `pub` items (`mod`, `struct`, `enum`, `trait`, `fn`, `type`, `const`, `use`).
    pub pub_items: Vec<String>,
}

impl LocalCrateApi {
    /// Serializes this inspected crate API into a typed JSON object.
    #[must_use]
    pub fn to_json_value(&self) -> Value {
        let mut m = BTreeMap::new();
        m.insert("name".to_string(), Value::Str(self.name.clone()));
        if let Some(ref ver) = self.version {
            m.insert("version".to_string(), Value::Str(ver.clone()));
        }
        m.insert(
            "source_root".to_string(),
            Value::Str(self.source_root.clone()),
        );
        if let Some(ref desc) = self.description {
            m.insert("description".to_string(), Value::Str(desc.clone()));
        }
        m.insert(
            "features".to_string(),
            Value::Array(self.features.iter().cloned().map(Value::Str).collect()),
        );
        m.insert(
            "doc_summary".to_string(),
            Value::Array(self.doc_summary.iter().cloned().map(Value::Str).collect()),
        );
        m.insert(
            "pub_item_count".to_string(),
            int_from_usize(self.pub_items.len()),
        );
        m.insert(
            "pub_items".to_string(),
            Value::Array(self.pub_items.iter().cloned().map(Value::Str).collect()),
        );
        Value::Object(m)
    }

    /// Renders this inspected crate API as concise Markdown for agent or terminal consumption.
    #[must_use]
    pub fn render_markdown(&self) -> String {
        let ver = self.version.as_deref().unwrap_or("unknown");
        let mut out = format!("# Crate API: `{}` (`{ver}`)\n\n", self.name);
        out.push_str(&format!("- **Source**: `{}`\n", self.source_root));
        if let Some(ref desc) = self.description {
            out.push_str(&format!("- **Description**: {desc}\n"));
        }
        if self.features.is_empty() {
            out.push_str("- **Features**: none\n");
        } else {
            out.push_str(&format!("- **Features**: {}\n", self.features.join(", ")));
        }
        if !self.doc_summary.is_empty() {
            out.push_str("\n## Crate Docs\n");
            for line in &self.doc_summary {
                out.push_str(&format!("> {line}\n"));
            }
        }
        out.push_str("\n## Public Surface (`src/lib.rs`)\n");
        if self.pub_items.is_empty() {
            out.push_str("- No top-level `pub` declarations found.\n");
        } else {
            out.push_str("```rust\n");
            for item in &self.pub_items {
                out.push_str(item);
                out.push('\n');
            }
            out.push_str("```\n");
        }
        out
    }
}

/// Inspects a workspace crate or locally cached `$CARGO_HOME/registry/src` crate offline.
///
/// # Errors
/// Returns a self-explanatory error if `crate_name` is invalid or not present locally.
pub fn inspect_local_crate(
    root: &Path,
    crate_name: &str,
    lock_version: Option<&str>,
) -> Result<LocalCrateApi, String> {
    let clean_name = crate_name.trim();
    if clean_name.is_empty()
        || clean_name.contains('/')
        || clean_name.contains('\\')
        || clean_name.contains("..")
    {
        return Err(format!(
            "Invalid crate name '{crate_name}'. Pass a plain Cargo package name such as `serde` or `core-contract`."
        ));
    }

    if let Some(ws_dir) = find_workspace_crate_dir(root, clean_name) {
        return read_crate_from_dir(&ws_dir, clean_name, lock_version);
    }

    let cargo_home = resolve_cargo_home();
    let reg_src = cargo_home.join("registry/src");
    if let Some(reg_dir) = find_registry_crate_dir(&reg_src, clean_name, lock_version) {
        return read_crate_from_dir(&reg_dir, clean_name, lock_version);
    }

    let ver_hint = lock_version.map_or_else(String::new, |v| format!(" (version {v})"));
    Err(format!(
        "Crate '{clean_name}'{ver_hint} was not found in this workspace or local Cargo cache ('{}'). Run `cargo fetch` to cache dependencies offline, then retry.",
        reg_src.display()
    ))
}

fn find_workspace_crate_dir(root: &Path, target: &str) -> Option<PathBuf> {
    let mut dirs = vec![root.to_path_buf()];
    if let Ok(entries) = fs::read_dir(root.join("crates")) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() {
                dirs.push(p);
            }
        }
    }
    for dir in dirs {
        let manifest = dir.join("Cargo.toml");
        let Ok(raw) = read_bounded_non_symlink(&manifest) else {
            continue;
        };
        if let Some(pkg) = parse_package_name(&raw)
            && crate_names_match(&pkg, target)
        {
            return Some(dir);
        }
    }
    None
}

fn resolve_cargo_home() -> PathBuf {
    if let Some(val) = std::env::var_os("CARGO_HOME").filter(|s| !s.is_empty()) {
        return PathBuf::from(val);
    }
    if let Some(home) = std::env::var_os("HOME").filter(|s| !s.is_empty()) {
        return PathBuf::from(home).join(".cargo");
    }
    PathBuf::from(".cargo")
}

fn find_registry_crate_dir(
    reg_src: &Path,
    crate_name: &str,
    lock_version: Option<&str>,
) -> Option<PathBuf> {
    let indices = fs::read_dir(reg_src).ok()?;
    let mut candidates: Vec<(String, PathBuf)> = Vec::new();
    for idx_entry in indices.flatten() {
        let idx_path = idx_entry.path();
        if !idx_path.is_dir() {
            continue;
        }
        let Ok(pkgs) = fs::read_dir(&idx_path) else {
            continue;
        };
        for pkg_entry in pkgs.flatten() {
            let p = pkg_entry.path();
            if !p.is_dir() {
                continue;
            }
            let Some(dir_name) = p.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            if let Some(ver) = match_dir_version(dir_name, crate_name) {
                if lock_version.is_some_and(|wanted| wanted == ver) {
                    return Some(p);
                }
                candidates.push((ver.to_string(), p));
            }
        }
    }
    candidates.sort_by_key(|a| parse_semver_key(&a.0));
    candidates.pop().map(|(_, p)| p)
}

fn match_dir_version<'a>(dir_name: &'a str, target: &str) -> Option<&'a str> {
    let hyphen = target.replace('_', "-");
    let under = target.replace('-', "_");
    for candidate in [target, hyphen.as_str(), under.as_str()] {
        if let Some(rest) = dir_name.strip_prefix(candidate)
            && let Some(ver) = rest.strip_prefix('-')
            && ver.chars().next().is_some_and(|c| c.is_ascii_digit())
        {
            return Some(ver);
        }
    }
    None
}

fn read_crate_from_dir(
    dir: &Path,
    requested_name: &str,
    lock_version: Option<&str>,
) -> Result<LocalCrateApi, String> {
    let manifest_raw = read_bounded_non_symlink(&dir.join("Cargo.toml"))?;
    let meta = parse_manifest_meta(&manifest_raw);
    let lib_path = if dir.join("src/lib.rs").is_file() {
        dir.join("src/lib.rs")
    } else {
        dir.join("src/main.rs")
    };
    let (doc_summary, pub_items) = if lib_path.is_file() {
        let src_raw = read_bounded_non_symlink(&lib_path)?;
        extract_lib_surface(&src_raw)
    } else {
        (Vec::new(), Vec::new())
    };
    Ok(LocalCrateApi {
        name: meta.name.unwrap_or_else(|| requested_name.to_string()),
        version: meta
            .version
            .or_else(|| lock_version.map(ToString::to_string)),
        source_root: dir.display().to_string(),
        description: meta.description,
        features: meta.features,
        doc_summary,
        pub_items,
    })
}

fn read_bounded_non_symlink(path: &Path) -> Result<String, String> {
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

struct ManifestMeta {
    name: Option<String>,
    version: Option<String>,
    description: Option<String>,
    features: Vec<String>,
}

fn parse_package_name(raw: &str) -> Option<String> {
    parse_manifest_meta(raw).name
}

fn parse_manifest_meta(raw: &str) -> ManifestMeta {
    let mut section = String::new();
    let mut meta = ManifestMeta {
        name: None,
        version: None,
        description: None,
        features: Vec::new(),
    };
    for raw_line in raw.lines() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            section = line[1..line.len() - 1].trim().to_string();
            continue;
        }
        let Some((lhs, rhs)) = line.split_once('=') else {
            continue;
        };
        let key = lhs.trim();
        let val = rhs.trim().trim_matches('"').trim_matches('\'').to_string();
        if section == "package" {
            match key {
                "name" => meta.name = Some(val),
                "version" if val != "{ workspace = true }" => meta.version = Some(val),
                "description" => meta.description = Some(val),
                _ => {}
            }
        } else if section == "features" {
            meta.features.push(key.to_string());
        }
    }
    meta.features.sort();
    meta
}

fn extract_lib_surface(src: &str) -> (Vec<String>, Vec<String>) {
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

fn crate_names_match(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b) || a.replace('-', "_") == b.replace('-', "_")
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
    use std::sync::atomic::{AtomicU64, Ordering};

    static API_SEQ: AtomicU64 = AtomicU64::new(0);

    #[test]
    fn inspects_workspace_crate_docs_features_and_pub_items() {
        let id = API_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("deslop-api-{}-{id}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("src")).unwrap();
        fs::write(
            dir.join("Cargo.toml"),
            "[package]\nname = \"my_lib\"\nversion = \"0.3.2\"\ndescription = \"Demo crate\"\n[features]\nserde = []\n",
        )
        .unwrap();
        fs::write(
            dir.join("src/lib.rs"),
            "//! Typed demo library.\n\npub struct Client {\n    id: u64,\n}\n\npub fn connect(\n    addr: &str,\n) -> Client {\n    let _ = addr;\n    Client { id: 1 }\n}\n",
        )
        .unwrap();

        let api = inspect_local_crate(&dir, "my-lib", None).unwrap();
        assert_eq!(api.name, "my_lib");
        assert_eq!(api.version.as_deref(), Some("0.3.2"));
        assert_eq!(api.features, vec!["serde".to_string()]);
        assert_eq!(api.doc_summary, vec!["Typed demo library.".to_string()]);
        assert!(
            api.pub_items
                .iter()
                .any(|i| i.contains("pub struct Client"))
        );
        assert!(api.pub_items.iter().any(|i| i.contains("pub fn connect(")));
        assert!(api.render_markdown().contains("Public Surface"));

        let _ = fs::remove_dir_all(&dir);
    }
}
