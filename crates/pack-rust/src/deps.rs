//! Zero-dependency single-pass `Cargo.lock` analyzer for duplicate semver versions and native TLS C-deps.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

/// Report generated from `<root>/Cargo.lock`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CargoDepsReport {
    /// Total resolved `[[package]]` entries in `Cargo.lock`.
    pub total_packages: usize,
    /// Crates appearing with >= 2 distinct versions, ordered by crate name then semver.
    pub duplicate_crates: BTreeMap<String, Vec<String>>,
    /// Detected native OpenSSL / native-tls crates that complicate cross-platform builds.
    pub native_tls_crates: Vec<(String, String)>,
}

/// Parses `<root>/Cargo.lock` once and extracts duplicate versions and native TLS crates.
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
    Ok(parse_cargo_lock_text(&raw))
}

/// Pure text parser for `Cargo.lock` (v3/v4).
#[must_use]
pub fn parse_cargo_lock_text(raw: &str) -> CargoDepsReport {
    let mut versions_by_name: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut total_packages = 0usize;
    let mut current_name: Option<String> = None;
    let mut current_version: Option<String> = None;

    let flush = |name_opt: &mut Option<String>,
                 ver_opt: &mut Option<String>,
                 total: &mut usize,
                 map: &mut BTreeMap<String, BTreeSet<String>>| {
        if let (Some(name), Some(ver)) = (name_opt.take(), ver_opt.take()) {
            *total += 1;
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
                &mut total_packages,
                &mut versions_by_name,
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
            }
        }
    }
    flush(
        &mut current_name,
        &mut current_version,
        &mut total_packages,
        &mut versions_by_name,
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
    }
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
