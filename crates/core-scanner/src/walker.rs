//! Symlink-safe parallel file walker and git repository state helpers.

use std::collections::BTreeSet;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use core_contract::types::{FileScope, Lang, RepoConfig};
use core_io::{normalize_rel_path, run_command_bounded};
use ignore::WalkBuilder;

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

const MAX_SOURCE_READ_BYTES: usize = 16 * 1024 * 1024;
const MAX_AGNOSTIC_READ_BYTES: usize = 2 * 1024 * 1024;

/// Reads and caches UTF-8 source text once per file across all core and pack scanners.
#[must_use]
pub fn read_file_text(file: &ScannedFile) -> Option<&str> {
    file.cached_text
        .get_or_init(|| {
            let cap = if file.lang == Lang::Agnostic {
                MAX_AGNOSTIC_READ_BYTES
            } else {
                MAX_SOURCE_READ_BYTES
            };
            let handle = fs::File::open(&file.abs_path).ok()?;
            let limit = u64::try_from(cap.saturating_add(1)).unwrap_or(u64::MAX);
            let mut buf = Vec::new();
            handle.take(limit).read_to_end(&mut buf).ok()?;
            if buf.len() > cap {
                return None;
            }
            String::from_utf8(buf).ok()
        })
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

/// Walks `root` safely (skipping symlinks, `.gitignore` rules, build outputs, and configured excluded directories).
#[must_use]
pub fn discover_files(root: &Path, config: &RepoConfig) -> Vec<ScannedFile> {
    let mut out = Vec::new();
    let root_owned = root.to_path_buf();
    let exclude_dirs = config.exclude_dirs.clone();

    let mut builder = WalkBuilder::new(root);
    builder
        .hidden(false)
        .git_ignore(true)
        .git_exclude(true)
        .git_global(false)
        .parents(false)
        .require_git(false)
        .follow_links(false)
        .filter_entry(move |entry| {
            if entry.depth() == 0 {
                return true;
            }
            if entry.path_is_symlink() {
                return false;
            }
            let Some(name_str) = entry.file_name().to_str() else {
                return false;
            };
            let is_dir = entry.file_type().is_some_and(|ft| ft.is_dir());
            if is_dir {
                let Some(rel) = normalize_rel_path(&root_owned, entry.path()) else {
                    return false;
                };
                return !should_skip_dir(name_str, &rel, &exclude_dirs);
            }
            true
        });

    for result in builder.build() {
        let Ok(entry) = result else {
            continue;
        };
        if entry.depth() == 0 || entry.path_is_symlink() {
            continue;
        }
        if !entry.file_type().is_some_and(|ft| ft.is_file()) {
            continue;
        }
        let path = entry.path().to_path_buf();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() || !meta.is_file() {
            continue;
        }
        let Some(rel) = normalize_rel_path(root, &path) else {
            continue;
        };
        let Some(name_str) = entry.file_name().to_str() else {
            continue;
        };
        let (lang, is_manifest) = classify_file(name_str);
        let scope = classify_scope(&rel, name_str);
        let mut sf = new_scanned_file(rel, path, lang, scope);
        sf.is_manifest = is_manifest;
        out.push(sf);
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

/// Returns set of workspace-relative paths modified or untracked according to `git status --porcelain=v1 -z`.
#[must_use]
pub fn git_changed_files(root: &Path) -> Option<BTreeSet<String>> {
    let out = run_command_bounded("git", &["status", "--porcelain=v1", "-z"], root, 3_000).ok()?;
    if out.exit_code != Some(0) {
        return None;
    }
    Some(parse_porcelain_z(&out.stdout))
}

/// Parses NUL-delimited `git status --porcelain=v1 -z` output into normalized POSIX paths.
#[must_use]
pub fn parse_porcelain_z(stdout: &str) -> BTreeSet<String> {
    let mut set = BTreeSet::new();
    let mut tokens = stdout.split('\0');
    while let Some(entry) = tokens.next() {
        if entry.len() < 4 || entry.as_bytes().get(2) != Some(&b' ') {
            continue;
        }
        let xy = &entry[..2];
        let path = &entry[3..];
        if xy.contains('R') || xy.contains('C') {
            let _ = tokens.next();
        }
        if !path.is_empty() {
            set.insert(path.replace('\\', "/"));
        }
    }
    set
}

fn should_skip_dir(name: &str, rel: &str, exclude_dirs: &[String]) -> bool {
    if DEFAULT_SKIP_DIRS.contains(&name) {
        return true;
    }
    exclude_dirs
        .iter()
        .any(|ex| rel == ex || rel.starts_with(&format!("{ex}/")) || name == ex)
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

    #[test]
    fn parse_porcelain_z_handles_renames_spaces_and_unicode() {
        let raw = "R  dir with spaces/新文件.rs\0old/旧.rs\0 M crates/a/b.rs\0?? un tracked/c.rs\0";
        let paths = parse_porcelain_z(raw);
        assert!(paths.contains("dir with spaces/新文件.rs"));
        assert!(!paths.contains("old/旧.rs"));
        assert!(paths.contains("crates/a/b.rs"));
        assert!(paths.contains("un tracked/c.rs"));
        assert_eq!(paths.len(), 3);
    }

    #[test]
    fn read_file_text_rejects_oversized_agnostic_files_and_accepts_rust() {
        let dir = std::env::temp_dir().join(format!("deslop-walker-cap-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let big_path = dir.join("big.txt");
        fs::write(&big_path, vec![b'a'; 3 * 1024 * 1024]).unwrap();
        let big = new_scanned_file(
            "big.txt".to_string(),
            big_path,
            Lang::Agnostic,
            FileScope::Production,
        );
        assert!(read_file_text(&big).is_none());

        let small_path = dir.join("lib.rs");
        fs::write(&small_path, "pub fn ok() {}\n").unwrap();
        let small = new_scanned_file(
            "lib.rs".to_string(),
            small_path,
            Lang::Rust,
            FileScope::Production,
        );
        assert_eq!(read_file_text(&small), Some("pub fn ok() {}\n"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn walker_honors_gitignore_wildcards_and_negation() {
        let dir = std::env::temp_dir().join(format!("deslop-walker-ignore-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("src")).unwrap();
        fs::write(dir.join(".gitignore"), "*.gen.rs\n!keep.gen.rs\n").unwrap();
        fs::write(dir.join("skip.gen.rs"), "pub fn skipped() {}\n").unwrap();
        fs::write(dir.join("keep.gen.rs"), "pub fn kept() {}\n").unwrap();
        fs::write(dir.join("src/lib.rs"), "pub fn ok() {}\n").unwrap();

        let files = discover_files(&dir, &RepoConfig::default());
        let rels: BTreeSet<&str> = files.iter().map(|f| f.rel_path.as_str()).collect();
        let _ = fs::remove_dir_all(&dir);

        assert!(!rels.contains("skip.gen.rs"), "got: {rels:?}");
        assert!(rels.contains("keep.gen.rs"), "got: {rels:?}");
        assert!(rels.contains("src/lib.rs"), "got: {rels:?}");
    }
}
