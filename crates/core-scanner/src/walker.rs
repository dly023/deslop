//! Symlink-safe parallel file walker and git repository state helpers.

use std::collections::BTreeSet;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use core_contract::types::{FileScope, Lang, RepoConfig};
use core_io::{normalize_rel_path, run_command_bounded};
use ignore::{ParallelVisitor, ParallelVisitorBuilder, WalkBuilder, WalkState};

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
];

struct CollectorBuilder<'a> {
    root: &'a Path,
    collected: &'a Mutex<Vec<ScannedFile>>,
}

impl<'s> ParallelVisitorBuilder<'s> for CollectorBuilder<'s> {
    fn build(&mut self) -> Box<dyn ParallelVisitor + 's> {
        Box::new(CollectorWorker {
            root: self.root,
            local: Vec::new(),
            collected: self.collected,
        })
    }
}

struct CollectorWorker<'a> {
    root: &'a Path,
    local: Vec<ScannedFile>,
    collected: &'a Mutex<Vec<ScannedFile>>,
}

impl ParallelVisitor for CollectorWorker<'_> {
    fn visit(&mut self, entry: Result<ignore::DirEntry, ignore::Error>) -> WalkState {
        let Ok(entry) = entry else {
            return WalkState::Continue;
        };
        if entry.depth() == 0 || entry.path_is_symlink() {
            return WalkState::Continue;
        }
        if !entry.file_type().is_some_and(|ft| ft.is_file()) {
            return WalkState::Continue;
        }
        let Some(name_str) = entry.file_name().to_str() else {
            return WalkState::Continue;
        };
        let Some(rel) = normalize_rel_path(self.root, entry.path()) else {
            return WalkState::Continue;
        };
        let (lang, is_manifest) = classify_file(name_str);
        let scope = classify_scope(&rel, name_str);
        let path = entry.into_path();
        let mut sf = new_scanned_file(rel, path, lang, scope);
        sf.is_manifest = is_manifest;
        self.local.push(sf);
        WalkState::Continue
    }
}

impl Drop for CollectorWorker<'_> {
    fn drop(&mut self) {
        if self.local.is_empty() {
            return;
        }
        if let Ok(mut guard) = self.collected.lock() {
            guard.append(&mut self.local);
        }
    }
}

/// Walks `root` safely in parallel (skipping symlinks, `.gitignore` rules, build outputs, and configured excluded directories).
#[must_use]
pub fn discover_files(root: &Path, config: &RepoConfig) -> Vec<ScannedFile> {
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

    let collected = Mutex::new(Vec::new());
    let mut visitor_builder = CollectorBuilder {
        root,
        collected: &collected,
    };
    builder.build_parallel().visit(&mut visitor_builder);

    let mut out = collected.into_inner().unwrap_or_default();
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
        let Some(xy) = entry.get(..2) else {
            continue;
        };
        let Some(path) = entry.get(3..) else {
            continue;
        };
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
    exclude_dirs.iter().any(|ex| {
        let trimmed = ex.trim_end_matches('/');
        rel == trimmed
            || name == ex
            || (rel.starts_with(trimmed) && rel.as_bytes().get(trimmed.len()) == Some(&b'/'))
    })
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
mod tests;
