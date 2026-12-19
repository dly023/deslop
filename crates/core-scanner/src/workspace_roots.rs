//! Unified monorepo project root discovery (`Cargo.toml`, `go.mod`, `package.json`/`tsconfig.json`)
//! and lightweight path glob matching shared across scanners and gates.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use core_contract::types::{Lang, RepoConfig};

use crate::walker::{ScannedFile, discover_files, read_file_text};

const SKIP_ROOT_SEGMENTS: &[&str] = &[
    "archive",
    "target",
    "node_modules",
    "vendor",
    "third_party",
    "build",
    "dist",
];

/// Single-walk workspace snapshot combining discovered files and derived language project roots.
#[derive(Debug, Clone)]
pub struct WorkspaceSnapshot {
    files: Vec<ScannedFile>,
    roots: WorkspaceRoots,
}

impl WorkspaceSnapshot {
    /// Walks `root` once honoring `config.exclude_dirs`, `.gitignore`, and symlink safety.
    #[must_use]
    pub fn discover(root: &Path, config: &RepoConfig) -> Self {
        let files = discover_files(root, config);
        let roots = WorkspaceRoots::from_files(root, &files);
        Self { files, roots }
    }

    /// Builds a snapshot from an already-discovered file list without re-walking disk.
    #[must_use]
    pub fn from_discovered_files(root: &Path, files: Vec<ScannedFile>) -> Self {
        let roots = WorkspaceRoots::from_files(root, &files);
        Self { files, roots }
    }

    /// All discovered workspace files sorted by relative POSIX path.
    #[must_use]
    pub fn files(&self) -> &[ScannedFile] {
        &self.files
    }

    /// Language project roots derived zero-I/O from `files()`.
    #[must_use]
    pub fn roots(&self) -> &WorkspaceRoots {
        &self.roots
    }
}

/// Discovered project roots per language, represented as sorted workspace-relative
/// POSIX directory prefixes (`""` for the repository root, `"apps/web"` for `<root>/apps/web`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorkspaceRoots {
    rust_roots: Vec<String>,
    go_roots: Vec<String>,
    ts_roots: Vec<String>,
}

impl WorkspaceRoots {
    /// Cargo project roots (parent Cargo workspaces deduplicate member subcrates).
    #[must_use]
    pub fn rust_roots(&self) -> &[String] {
        &self.rust_roots
    }

    /// Independent Go module roots containing `go.mod` (root and nested).
    #[must_use]
    pub fn go_roots(&self) -> &[String] {
        &self.go_roots
    }

    /// TypeScript/frontend project roots containing `package.json` or `tsconfig.json`.
    #[must_use]
    pub fn ts_roots(&self) -> &[String] {
        &self.ts_roots
    }

    /// Derives language roots zero-I/O from already-discovered `ScannedFile` entries.
    #[must_use]
    pub fn from_files(root: &Path, files: &[ScannedFile]) -> Self {
        let mut rust_all = BTreeSet::new();
        let mut rust_workspaces = BTreeSet::new();
        let mut go_all = BTreeSet::new();
        let mut ts_all = BTreeSet::new();
        let mut ts_workspaces = BTreeSet::new();

        for file in files {
            if !file.is_manifest {
                continue;
            }
            let prefix = dir_prefix(&file.rel_path);
            if !is_discoverable_root_prefix(prefix) {
                continue;
            }
            match file.lang {
                Lang::Rust if file_name_of(&file.rel_path) == "Cargo.toml" => {
                    if read_file_text(file).is_some_and(|raw| raw.contains("[workspace]")) {
                        rust_workspaces.insert(prefix.to_string());
                    }
                    rust_all.insert(prefix.to_string());
                }
                Lang::Go if file_name_of(&file.rel_path) == "go.mod" => {
                    go_all.insert(prefix.to_string());
                }
                Lang::TypeScript => {
                    let fname = file_name_of(&file.rel_path);
                    if (fname == "package.json" || fname == "tsconfig.json")
                        && ((fname == "package.json"
                            && read_file_text(file)
                                .is_some_and(|raw| raw.contains("\"workspaces\"")))
                            || root.join(prefix).join("pnpm-workspace.yaml").is_file())
                    {
                        ts_workspaces.insert(prefix.to_string());
                    }
                    if fname == "package.json" || fname == "tsconfig.json" {
                        ts_all.insert(prefix.to_string());
                    }
                }
                _ => {}
            }
        }

        Self {
            rust_roots: filter_covered_children(rust_all, &rust_workspaces),
            go_roots: go_all.into_iter().collect(),
            ts_roots: filter_covered_children(ts_all, &ts_workspaces),
        }
    }

    /// Bounded filesystem discovery (up to depth 3) for `detect`, `collect_provenance`, and `gate` hooks.
    #[must_use]
    pub fn discover_on_disk(root: &Path) -> Self {
        let mut rust_all = BTreeSet::new();
        let mut rust_workspaces = BTreeSet::new();
        let mut go_all = BTreeSet::new();
        let mut ts_all = BTreeSet::new();
        let mut ts_workspaces = BTreeSet::new();

        collect_roots_recursive(
            root,
            "",
            0,
            &mut rust_all,
            &mut rust_workspaces,
            &mut go_all,
            &mut ts_all,
            &mut ts_workspaces,
        );

        Self {
            rust_roots: filter_covered_children(rust_all, &rust_workspaces),
            go_roots: go_all.into_iter().collect(),
            ts_roots: filter_covered_children(ts_all, &ts_workspaces),
        }
    }
}

/// Returns `true` if `rel_path` matches a slash-separated glob (`*` = 1 segment, `**` = 0+ segments).
#[must_use]
pub fn path_glob_matches(pattern: &str, rel_path: &str) -> bool {
    let pat = normalize_glob(pattern);
    let cand = normalize_glob(rel_path);
    if pat == cand {
        return true;
    }
    let pat_segs: Vec<&str> = pat.split('/').filter(|s| !s.is_empty()).collect();
    let cand_segs: Vec<&str> = cand.split('/').filter(|s| !s.is_empty()).collect();
    seg_match(&pat_segs, &cand_segs)
}

#[expect(
    clippy::too_many_arguments,
    reason = "Recursive bounded directory traversal populates language root sets in one pass"
)]
fn collect_roots_recursive(
    dir: &Path,
    prefix: &str,
    depth: usize,
    rust_all: &mut BTreeSet<String>,
    rust_workspaces: &mut BTreeSet<String>,
    go_all: &mut BTreeSet<String>,
    ts_all: &mut BTreeSet<String>,
    ts_workspaces: &mut BTreeSet<String>,
) {
    let cargo = dir.join("Cargo.toml");
    if cargo.is_file() {
        rust_all.insert(prefix.to_string());
        if fs::read_to_string(&cargo).is_ok_and(|raw| raw.contains("[workspace]")) {
            rust_workspaces.insert(prefix.to_string());
        }
    }
    if dir.join("go.mod").is_file() {
        go_all.insert(prefix.to_string());
    }
    let pkg_json = dir.join("package.json");
    let tsconfig = dir.join("tsconfig.json");
    if pkg_json.is_file() || tsconfig.is_file() {
        ts_all.insert(prefix.to_string());
        if (pkg_json.is_file()
            && fs::read_to_string(&pkg_json).is_ok_and(|raw| raw.contains("\"workspaces\"")))
            || dir.join("pnpm-workspace.yaml").is_file()
        {
            ts_workspaces.insert(prefix.to_string());
        }
    }

    if depth >= 3 {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if name_str.starts_with('.') || SKIP_ROOT_SEGMENTS.contains(&name_str.as_ref()) {
            continue;
        }
        let next_prefix = if prefix.is_empty() {
            name_str.into_owned()
        } else {
            format!("{prefix}/{name_str}")
        };
        collect_roots_recursive(
            &path,
            &next_prefix,
            depth + 1,
            rust_all,
            rust_workspaces,
            go_all,
            ts_all,
            ts_workspaces,
        );
    }
}

fn filter_covered_children(all: BTreeSet<String>, workspaces: &BTreeSet<String>) -> Vec<String> {
    all.into_iter()
        .filter(|dir| {
            !workspaces.iter().any(|ws| {
                if ws == dir {
                    return false;
                }
                if ws.is_empty() {
                    return true;
                }
                dir.starts_with(ws) && dir.as_bytes().get(ws.len()) == Some(&b'/')
            })
        })
        .collect()
}

fn is_discoverable_root_prefix(prefix: &str) -> bool {
    if prefix.is_empty() {
        return true;
    }
    let mut depth = 0usize;
    for seg in prefix.split('/') {
        depth += 1;
        if depth > 3 || seg.starts_with('.') || SKIP_ROOT_SEGMENTS.contains(&seg) {
            return false;
        }
    }
    true
}

fn dir_prefix(rel_path: &str) -> &str {
    rel_path.rsplit_once('/').map_or("", |(dir, _)| dir)
}

fn file_name_of(rel_path: &str) -> &str {
    rel_path.rsplit_once('/').map_or(rel_path, |(_, name)| name)
}

fn normalize_glob(raw: &str) -> &str {
    let trimmed = raw.trim().trim_matches('/');
    if trimmed == "." { "" } else { trimmed }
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
    if pat[0] == "*" || segment_wildcard(pat[0], cand[0]) {
        return seg_match(&pat[1..], &cand[1..]);
    }
    false
}

fn segment_wildcard(pat: &str, text: &str) -> bool {
    if !pat.contains('*') {
        return pat == text;
    }
    let parts: Vec<&str> = pat.split('*').collect();
    let Some(first) = parts.first() else {
        return false;
    };
    let Some(last) = parts.last() else {
        return false;
    };
    if !text.starts_with(first) || !text.ends_with(last) {
        return false;
    }
    let mut pos = first.len();
    let limit = text.len().saturating_sub(last.len());
    if pos > limit {
        return false;
    }
    for mid in &parts[1..parts.len().saturating_sub(1)] {
        if mid.is_empty() {
            continue;
        }
        let Some(found) = text.get(pos..limit).and_then(|slice| slice.find(mid)) else {
            return false;
        };
        pos += found + mid.len();
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static SEQ: AtomicU64 = AtomicU64::new(0);

    #[test]
    fn discovers_nested_go_modules_even_when_root_has_go_mod_and_dedups_cargo_workspace() {
        let id = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("deslop-wsroots-{}-{id}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("crates/core")).unwrap();
        fs::create_dir_all(dir.join("tools")).unwrap();
        fs::create_dir_all(dir.join("web")).unwrap();
        fs::write(
            dir.join("Cargo.toml"),
            "[workspace]\nmembers = [\"crates/*\"]\n",
        )
        .unwrap();
        fs::write(
            dir.join("crates/core/Cargo.toml"),
            "[package]\nname=\"c\"\n",
        )
        .unwrap();
        fs::write(dir.join("go.mod"), "module example.com/root\ngo 1.23\n").unwrap();
        fs::write(
            dir.join("tools/go.mod"),
            "module example.com/tools\ngo 1.23\n",
        )
        .unwrap();
        fs::write(dir.join("web/package.json"), "{}\n").unwrap();

        let roots = WorkspaceRoots::discover_on_disk(&dir);
        assert_eq!(roots.rust_roots(), &[""]);
        assert_eq!(roots.go_roots(), &["", "tools"]);
        assert_eq!(roots.ts_roots(), &["web"]);

        let snap = WorkspaceSnapshot::discover(&dir, &RepoConfig::default());
        assert_eq!(snap.roots(), &roots);
        assert!(!snap.files().is_empty());

        let excluded = RepoConfig {
            exclude_dirs: vec!["tools".to_string()],
            ..RepoConfig::default()
        };
        let snap_ex = WorkspaceSnapshot::discover(&dir, &excluded);
        assert_eq!(snap_ex.roots().go_roots(), &[""]);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn from_files_matches_depth_and_hidden_root_filters() {
        let id = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("deslop-wsroots-d-{}-{id}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("a/b/c/d")).unwrap();
        fs::create_dir_all(dir.join(".hidden")).unwrap();
        fs::write(dir.join("a/b/c/d/package.json"), "{}\n").unwrap();
        fs::write(dir.join(".hidden/package.json"), "{}\n").unwrap();
        fs::create_dir_all(dir.join("ok")).unwrap();
        fs::write(dir.join("ok/package.json"), "{}\n").unwrap();

        let disk = WorkspaceRoots::discover_on_disk(&dir);
        let snap = WorkspaceSnapshot::discover(&dir, &RepoConfig::default());
        assert_eq!(disk.ts_roots(), &["ok"]);
        assert_eq!(snap.roots(), &disk);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn glob_matches_segments_and_extensions() {
        assert!(path_glob_matches("src/**/*.rs", "src/ast/mod.rs"));
        assert!(path_glob_matches("*.rs", "main.rs"));
        assert!(!path_glob_matches("src/**/*.rs", "tests/a.rs"));
    }
}
