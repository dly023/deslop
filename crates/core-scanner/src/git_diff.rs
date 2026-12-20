//! Line-level Git diff hunk parsing and `--base <rev>` filtering for incremental D0 checks.
//!
// NOTICE: Hunk-intersection filtering adapted from alint-dev/alint:
// https://github.com/alint-dev/alint/blob/d3514910a89b29383aa729ef8e4aa06684bc586b/packages/cli/src/cli/commands/lint/changed-lines.ts#L1-L40

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use core_contract::types::Finding;
use core_io::run_command_bounded;

use crate::walker::git_changed_files;

/// 1-based inclusive line range added or modified in a Git diff.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LineRange {
    /// First modified line (1-based, inclusive).
    pub start: usize,
    /// Last modified line (1-based, inclusive).
    pub end: usize,
}

/// Map from workspace-relative POSIX file path to modified 1-based line ranges.
/// An empty `Vec<LineRange>` records a touched file with no added lines (e.g. pure deletion or rename).
pub type ChangedLineMap = BTreeMap<String, Vec<LineRange>>;

/// Rejects empty or option-like Git revisions (leading `-`) to prevent flag injection.
///
/// # Errors
/// Returns a self-explanatory message explaining why the revision cannot be passed to `git diff`.
pub fn validate_git_rev(rev: &str) -> Result<&str, String> {
    let trimmed = rev.trim();
    if trimmed.is_empty() || trimmed.starts_with('-') {
        return Err(format!(
            "Invalid `--base` revision '{rev}': revision must not be empty or start with '-'."
        ));
    }
    Ok(trimmed)
}

/// Parses `git diff -U0` stdout into a map of relative POSIX paths to modified line ranges.
#[must_use]
pub fn parse_unified_zero_diff(diff_stdout: &str) -> ChangedLineMap {
    let mut map = ChangedLineMap::new();
    let mut current_file: Option<String> = None;

    for line in diff_stdout.lines() {
        if let Some(rest) = line.strip_prefix("+++ ") {
            current_file = parse_diff_target_path(rest);
            if let Some(ref rel) = current_file {
                map.entry(rel.clone()).or_default();
            }
            continue;
        }
        if let Some(ref rel) = current_file
            && let Some(range) = parse_hunk_new_range(line)
        {
            map.entry(rel.clone()).or_default().push(range);
        }
    }

    map
}

/// Collects modified and untracked line ranges relative to `HEAD` (or `base_rev` when provided).
///
/// Returns `Ok(None)` when `root` is not inside a Git worktree.
///
/// # Errors
/// Returns an error if `base_rev` is invalid or `git diff --base <rev>` fails.
pub fn collect_git_changes(
    root: &Path,
    base_rev: Option<&str>,
) -> Result<Option<ChangedLineMap>, String> {
    let in_repo = run_command_bounded("git", &["rev-parse", "--is-inside-work-tree"], root, 3_000)
        .ok()
        .is_some_and(|out| out.exit_code == Some(0) && out.stdout.trim() == "true");
    if !in_repo {
        return Ok(None);
    }

    let mut map = if let Some(raw_rev) = base_rev {
        let rev = validate_git_rev(raw_rev)?;
        let out = run_command_bounded(
            "git",
            &["diff", "--no-color", "--no-ext-diff", "-U0", rev, "--"],
            root,
            5_000,
        )
        .map_err(|err| format!("Could not run `git diff` against '--base {rev}': {err}."))?;
        if out.exit_code != Some(0) {
            let msg = out.stderr.trim();
            return Err(if msg.is_empty() {
                format!(
                    "`git diff` against '--base {rev}' failed with exit code {:?}.",
                    out.exit_code
                )
            } else {
                format!("`git diff` against '--base {rev}' failed: {msg}.")
            });
        }
        parse_unified_zero_diff(&out.stdout)
    } else {
        collect_head_or_unborn_diff(root)
    };

    for untracked in git_untracked_files(root) {
        map.insert(
            untracked,
            vec![LineRange {
                start: 1,
                end: usize::MAX,
            }],
        );
    }

    if base_rev.is_none()
        && let Some(changed_files) = git_changed_files(root)
    {
        for rel in changed_files {
            map.entry(rel).or_default();
        }
    }

    Ok(Some(map))
}

/// Returns `true` when `finding` belongs to a meta/file-wide rule on a touched file or hits a modified line.
#[must_use]
pub fn finding_matches_changed_lines(finding: &Finding, changed: &ChangedLineMap) -> bool {
    if finding.file == "." || finding.file.starts_with(".deslop/") {
        return true;
    }
    let Some(ranges) = changed.get(&finding.file) else {
        return false;
    };
    if matches!(
        finding.rule_id.as_str(),
        "CORE_LARGE_FILE" | "CORE_BOUNDARY_DAG" | "RUST_LIB_MISSING_DENY_WARNINGS"
    ) {
        return true;
    }
    ranges
        .iter()
        .any(|range| finding.line >= range.start && finding.line <= range.end)
}

fn collect_head_or_unborn_diff(root: &Path) -> ChangedLineMap {
    let head_diff = run_command_bounded(
        "git",
        &["diff", "--no-color", "--no-ext-diff", "-U0", "HEAD", "--"],
        root,
        5_000,
    );
    if let Ok(out) = head_diff
        && out.exit_code == Some(0)
    {
        return parse_unified_zero_diff(&out.stdout);
    }
    let mut merged = ChangedLineMap::new();
    for args in [
        &["diff", "--no-color", "--no-ext-diff", "-U0", "--"][..],
        &[
            "diff",
            "--no-color",
            "--no-ext-diff",
            "-U0",
            "--cached",
            "--",
        ][..],
    ] {
        if let Ok(out) = run_command_bounded("git", args, root, 5_000)
            && out.exit_code == Some(0)
        {
            for (rel, mut ranges) in parse_unified_zero_diff(&out.stdout) {
                merged.entry(rel).or_default().append(&mut ranges);
            }
        }
    }
    merged
}

fn git_untracked_files(root: &Path) -> BTreeSet<String> {
    let Ok(out) = run_command_bounded(
        "git",
        &["ls-files", "--others", "--exclude-standard", "-z"],
        root,
        3_000,
    ) else {
        return BTreeSet::new();
    };
    if out.exit_code != Some(0) {
        return BTreeSet::new();
    }
    out.stdout
        .split('\0')
        .filter(|entry| !entry.is_empty())
        .map(|entry| entry.replace('\\', "/"))
        .collect()
}

fn parse_diff_target_path(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed == "/dev/null" {
        return None;
    }
    let unquoted = if let Some(inner) = trimmed.strip_prefix('"').and_then(|s| s.strip_suffix('"'))
    {
        unescape_git_path(inner)
    } else {
        trimmed.to_string()
    };
    let rel = unquoted.strip_prefix("b/").unwrap_or(&unquoted);
    let normalized = rel.replace('\\', "/");
    (!normalized.is_empty()).then_some(normalized)
}

fn unescape_git_path(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('"') => out.push('"'),
                Some('\\') => out.push('\\'),
                Some('t') => out.push('\t'),
                Some('n') => out.push('\n'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(ch);
        }
    }
    out
}

fn parse_hunk_new_range(line: &str) -> Option<LineRange> {
    let after_prefix = line.strip_prefix("@@ ")?;
    let header_end = after_prefix.find(" @@")?;
    let header = after_prefix.get(..header_end)?;
    let plus_part = header
        .split_whitespace()
        .find_map(|tok| tok.strip_prefix('+'))?;
    let (start_str, count_str) = match plus_part.split_once(',') {
        Some((s, c)) => (s, Some(c)),
        None => (plus_part, None),
    };
    let start = start_str.parse::<usize>().ok()?;
    let count = match count_str {
        Some(c) => c.parse::<usize>().ok()?,
        None => 1,
    };
    if count == 0 || start == 0 {
        return None;
    }
    Some(LineRange {
        start,
        end: start.saturating_add(count - 1),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use core_contract::types::{Lang, Layer, Severity};

    fn sample_finding(rule_id: &str, file: &str, line: usize) -> Finding {
        Finding {
            rule_id: rule_id.to_string(),
            lang: Lang::Rust,
            layer: Layer::StaticD0,
            severity: Severity::Error,
            file: file.to_string(),
            line,
            what: "sample finding".to_string(),
            why: "sample rationale text".to_string(),
            fix: "sample concrete fix".to_string(),
            snippet: String::new(),
        }
    }

    #[test]
    fn parses_single_multi_deletion_quoted_and_devnull_hunks() {
        let diff = "\
diff --git a/src/lib.rs b/src/lib.rs
--- a/src/lib.rs
+++ b/src/lib.rs
@@ -10 +15 @@ fn a() {
@@ -20,2 +25,4 @@ fn b() {
@@ -40,3 +48,0 @@ fn c() {
diff --git a/old.rs b/dev/null
--- a/old.rs
+++ /dev/null
@@ -1,5 +0,0 @@
diff --git \"a/dir/a\\\"b.rs\" \"b/dir/a\\\"b.rs\"
--- \"a/dir/a\\\"b.rs\"
+++ \"b/dir/a\\\"b.rs\"
@@ -1 +3 @@
";
        let map = parse_unified_zero_diff(diff);
        assert_eq!(
            map.get("src/lib.rs"),
            Some(&vec![
                LineRange { start: 15, end: 15 },
                LineRange { start: 25, end: 28 },
            ])
        );
        assert_eq!(
            map.get("dir/a\"b.rs"),
            Some(&vec![LineRange { start: 3, end: 3 }])
        );
        assert!(!map.contains_key("/dev/null"));
    }

    #[test]
    fn rejects_empty_or_option_prefixed_revs() {
        assert!(validate_git_rev("").is_err());
        assert!(validate_git_rev("   ").is_err());
        assert!(validate_git_rev("--upload-pack=evil").is_err());
        assert_eq!(validate_git_rev("HEAD~1").unwrap(), "HEAD~1");
    }

    #[test]
    fn matches_meta_structural_and_hunk_lines_precisely() {
        let mut map = ChangedLineMap::new();
        map.insert(
            "src/lib.rs".to_string(),
            vec![LineRange { start: 10, end: 12 }],
        );
        map.insert("src/deleted_lines.rs".to_string(), Vec::new());

        assert!(finding_matches_changed_lines(
            &sample_finding("CORE_BOUNDARY_DAG", ".", 1),
            &map
        ));
        assert!(finding_matches_changed_lines(
            &sample_finding("CORE_STALE_WAIVER", ".deslop/waivers.json", 1),
            &map
        ));
        assert!(finding_matches_changed_lines(
            &sample_finding("CORE_LARGE_FILE", "src/deleted_lines.rs", 1),
            &map
        ));
        assert!(!finding_matches_changed_lines(
            &sample_finding("RUST_PROD_UNWRAP", "src/lib.rs", 9),
            &map
        ));
        assert!(finding_matches_changed_lines(
            &sample_finding("RUST_PROD_UNWRAP", "src/lib.rs", 10),
            &map
        ));
        assert!(finding_matches_changed_lines(
            &sample_finding("RUST_PROD_UNWRAP", "src/lib.rs", 12),
            &map
        ));
        assert!(!finding_matches_changed_lines(
            &sample_finding("RUST_PROD_UNWRAP", "src/lib.rs", 13),
            &map
        ));
        assert!(!finding_matches_changed_lines(
            &sample_finding("RUST_PROD_UNWRAP", "src/untouched.rs", 10),
            &map
        ));
    }
}
