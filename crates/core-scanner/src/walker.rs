//! Symlink-safe parallel file walker and git repository state helpers.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use core_contract::fs_util::{normalize_rel_path, run_command_bounded};
use core_contract::types::{FileScope, Lang, RepoConfig};

/// Discovered source or manifest file in the workspace.
#[derive(Debug, Clone)]
pub struct ScannedFile {
    /// Workspace-relative POSIX path.
    pub rel_path: String,
    /// Absolute filesystem path.
    pub abs_path: PathBuf,
    /// Detected language family (or `Agnostic` for generic configs).
    pub lang: Lang,
    /// Production, test, bench, example, or build script scope.
    pub scope: FileScope,
    /// True if filename is `Cargo.toml`, `go.mod`, `package.json`, etc.
    pub is_manifest: bool,
    /// Lazy shared UTF-8 source cache populated on first `read_text` call.
    pub cached_text: Arc<OnceLock<Option<String>>>,
}

impl PartialEq for ScannedFile {
    fn eq(&self, other: &Self) -> bool {
        self.rel_path == other.rel_path
            && self.abs_path == other.abs_path
            && self.lang == other.lang
            && self.scope == other.scope
            && self.is_manifest == other.is_manifest
    }
}

impl Eq for ScannedFile {}

/// Creates a source file descriptor with an empty lazy UTF-8 text cache.
#[must_use]
pub fn new_scanned_file(
    rel_path: String,
    abs_path: PathBuf,
    lang: Lang,
    scope: FileScope,
) -> ScannedFile {
    ScannedFile {
        rel_path,
        abs_path,
        lang,
        scope,
        is_manifest: false,
        cached_text: Arc::new(OnceLock::new()),
    }
}

/// Reads and caches UTF-8 source text once per file across all core and pack scanners.
#[must_use]
pub fn read_file_text(file: &ScannedFile) -> Option<&str> {
    file.cached_text
        .get_or_init(|| fs::read_to_string(&file.abs_path).ok())
        .as_deref()
}

const DEFAULT_SKIP_DIRS: &[&str] = &[
    ".git",
    "target",
    "node_modules",
    "dist",
    "build",
    "vendor",
    ".deslop",
    ".ohmyrust",
];

/// Walks `root` safely (skipping symlinks, build outputs, and configured excluded directories).
#[must_use]
pub fn discover_files(root: &Path, config: &RepoConfig) -> Vec<ScannedFile> {
    let gitignore = load_simple_gitignore(root);
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];

    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            let Some(rel) = normalize_rel_path(root, &path) else {
                continue;
            };
            let name = entry.file_name();
            let Some(name_str) = name.to_str() else {
                continue;
            };

            if meta.is_dir() {
                if should_skip_dir(name_str, &rel, config, &gitignore) {
                    continue;
                }
                stack.push(path);
                continue;
            }

            if !meta.is_file() || is_ignored_rel(&rel, name_str, &gitignore) {
                continue;
            }

            let (lang, is_manifest) = classify_file(name_str);
            let scope = classify_scope(&rel, name_str);
            let mut sf = new_scanned_file(rel, path, lang, scope);
            sf.is_manifest = is_manifest;
            out.push(sf);
        }
    }

    out.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
    out
}

/// Returns `(git_head_sha, is_dirty)` for `root`, or `(None, false)` outside a git repo.
#[must_use]
pub fn git_head_and_dirty(root: &Path) -> (Option<String>, bool) {
    let head = run_command_bounded("git", &["rev-parse", "HEAD"], root, 3_000)
        .ok()
        .filter(|out| out.exit_code == Some(0))
        .map(|out| out.stdout.trim().to_string())
        .filter(|s| !s.is_empty());

    let dirty = if head.is_some() {
        run_command_bounded("git", &["status", "--porcelain"], root, 3_000)
            .ok()
            .filter(|out| out.exit_code == Some(0))
            .is_some_and(|out| !out.stdout.trim().is_empty())
    } else {
        false
    };

    (head, dirty)
}

/// Returns set of workspace-relative paths modified or untracked according to `git status --porcelain`.
#[must_use]
pub fn git_changed_files(root: &Path) -> Option<BTreeSet<String>> {
    let out = run_command_bounded("git", &["status", "--porcelain"], root, 3_000).ok()?;
    if out.exit_code != Some(0) {
        return None;
    }
    let mut set = BTreeSet::new();
    for line in out.stdout.lines() {
        if line.len() < 4 {
            continue;
        }
        let raw_path = line[3..].trim();
        let target = raw_path
            .rsplit_once(" -> ")
            .map_or(raw_path, |(_, rhs)| rhs)
            .trim_matches('"');
        if !target.is_empty() {
            set.insert(target.replace('\\', "/"));
        }
    }
    Some(set)
}

fn should_skip_dir(name: &str, rel: &str, config: &RepoConfig, gitignore: &[String]) -> bool {
    if DEFAULT_SKIP_DIRS.contains(&name) {
        return true;
    }
    if config
        .exclude_dirs
        .iter()
        .any(|ex| rel == ex || rel.starts_with(&format!("{ex}/")) || name == ex)
    {
        return true;
    }
    is_ignored_rel(rel, name, gitignore)
}

fn load_simple_gitignore(root: &Path) -> Vec<String> {
    let path = root.join(".gitignore");
    let Ok(raw) = fs::read_to_string(path) else {
        return Vec::new();
    };
    raw.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#') && !line.starts_with('!'))
        .map(|line| {
            line.trim_start_matches('/')
                .trim_end_matches('/')
                .to_string()
        })
        .filter(|line| !line.contains('*') && !line.is_empty())
        .collect()
}

fn is_ignored_rel(rel: &str, name: &str, patterns: &[String]) -> bool {
    patterns
        .iter()
        .any(|pat| name == pat || rel == pat || rel.starts_with(&format!("{pat}/")))
}

fn classify_file(name: &str) -> (Lang, bool) {
    match name {
        "Cargo.toml" => (Lang::Rust, true),
        "go.mod" | "go.work" | ".go-arch-lint.yml" => (Lang::Go, true),
        "package.json" | "tsconfig.json" => (Lang::TypeScript, true),
        _ => {
            if name.ends_with(".rs") {
                (Lang::Rust, false)
            } else if name.ends_with(".go") {
                (Lang::Go, false)
            } else if name.ends_with(".ts") || name.ends_with(".tsx") {
                (Lang::TypeScript, false)
            } else {
                (Lang::Agnostic, false)
            }
        }
    }
}

/// Public scope classification reusable by tests and scanners.
#[must_use]
pub fn classify_scope(rel: &str, name: &str) -> FileScope {
    let segs: Vec<&str> = rel.split('/').collect();
    if segs.iter().any(|&s| s == "benches" || s == "bench") || name.ends_with("_bench.rs") {
        return FileScope::Bench;
    }
    if segs.iter().any(|&s| s == "examples" || s == "example") {
        return FileScope::Example;
    }
    if name == "build.rs" && !rel.contains("/src/") && rel != "src/build.rs" {
        return FileScope::BuildScript;
    }
    if segs
        .iter()
        .any(|&s| matches!(s, "tests" | "test" | "__tests__" | "testdata"))
        || name == "tests.rs"
        || name.ends_with("_test.rs")
        || name.ends_with("_tests.rs")
        || name.ends_with("_test.go")
        || name.ends_with(".test.ts")
        || name.ends_with(".test.tsx")
        || name.ends_with(".test.js")
        || name.ends_with(".test.mjs")
        || name.ends_with(".spec.ts")
        || name.ends_with(".spec.tsx")
        || name.ends_with(".spec.js")
        || name.ends_with(".spec.mjs")
    {
        return FileScope::Test;
    }
    FileScope::Production
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scope_classification_distinguishes_prod_from_tests_and_build() {
        assert_eq!(
            classify_scope("src/lib.rs", "lib.rs"),
            FileScope::Production
        );
        assert_eq!(
            classify_scope("crates/a/src/build.rs", "build.rs"),
            FileScope::Production
        );
        assert_eq!(
            classify_scope("crates/a/build.rs", "build.rs"),
            FileScope::BuildScript
        );
        assert_eq!(
            classify_scope("crates/a/tests/e2e.rs", "e2e.rs"),
            FileScope::Test
        );
        assert_eq!(
            classify_scope("pkg/foo_test.go", "foo_test.go"),
            FileScope::Test
        );
        assert_eq!(
            classify_scope("web/app.test.tsx", "app.test.tsx"),
            FileScope::Test
        );
        assert_eq!(
            classify_scope("web/bridge.test.mjs", "bridge.test.mjs"),
            FileScope::Test
        );
        assert_eq!(
            classify_scope("benches/parse.rs", "parse.rs"),
            FileScope::Bench
        );
    }
}
