//! Target-triggered `tla-ts` (`tla`) D2 formal verification discovery, probing, and execution.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use core_contract::config::load_repo_config;
use core_contract::types::{Layer, RepoConfig, Status, StepResult};
use core_io::{normalize_rel_path, run_command_bounded, sanitize_terminal_text};
use core_runner::step_exec::run_bounded_step_timed;
use core_scanner::walker::{ScannedFile, discover_files};
use core_scanner::workspace_roots::WorkspaceRoots;

use crate::node_bin::{BinPlatform, local_bin_candidates};

const TLA_INSTALL_HINT: &str = "Install: bun add -d tla (or npm install -D tla)";

const AUTO_TLA_TS_SUFFIXES: &[&str] = &[".tla.ts", ".tla.tsx", ".tla.mts", ".tla.js", ".tla.mjs"];

/// Result of classifying configured `ts_tla_specs` entries relative to discovered TS targets.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TlaPartition {
    /// Valid workspace-relative specs living outside every discovered TS sub-package.
    pub unowned_root_specs: Vec<String>,
    /// Configured entries that are missing, symlinks, invalid, or escape the workspace.
    pub missing_or_invalid: Vec<String>,
}

/// Returns `true` for canonical `tla-ts` model filenames and `*.tla` files paired with a sibling `.cfg`.
#[must_use]
pub fn is_auto_tla_spec(rel_path: &str, abs_path: &Path) -> bool {
    AUTO_TLA_TS_SUFFIXES
        .iter()
        .any(|suffix| rel_path.ends_with(suffix))
        || (rel_path.ends_with(".tla") && abs_path.with_extension("cfg").is_file())
}

/// Whether the TypeScript workspace contains one discovered package root or several.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetLayout {
    /// One package root (allows package-relative fallback when a configured path does not exist at workspace root).
    SingleTarget,
    /// Multiple package roots (configured `ts_tla_specs` paths must be unambiguous workspace-relative paths).
    MultiTarget,
}

/// Discovers auto-detected and configured `tla-ts` specs owned by `target_root`, honoring `config.exclude_dirs`.
#[must_use]
pub fn discover_tla_specs(
    workspace_root: &Path,
    target_root: &Path,
    sub: &str,
    config: &RepoConfig,
    layout: TargetLayout,
) -> Vec<String> {
    let target_cfg = RepoConfig {
        exclude_dirs: exclude_dirs_for_target(&config.exclude_dirs, sub),
        ..RepoConfig::default()
    };
    let mut specs = BTreeSet::new();
    for file in discover_files(target_root, &target_cfg) {
        if is_auto_tla_spec(&file.rel_path, &file.abs_path) {
            specs.insert(file.rel_path);
        }
    }
    collect_configured_specs(workspace_root, target_root, sub, config, layout, &mut specs);
    specs.into_iter().collect()
}

/// Snapshot-aware variant of `discover_tla_specs` avoiding a second directory walk.
pub(crate) fn discover_tla_specs_in_snapshot(
    workspace_root: &Path,
    target_root: &Path,
    sub: &str,
    config: &RepoConfig,
    layout: TargetLayout,
    files: &[ScannedFile],
) -> Vec<String> {
    let mut specs = BTreeSet::new();
    let clean_sub = sub.trim().trim_matches('/');
    let prefix = if clean_sub.is_empty() {
        String::new()
    } else {
        format!("{clean_sub}/")
    };
    for file in files {
        let local_rel = if prefix.is_empty() {
            file.rel_path.as_str()
        } else if let Some(rest) = file.rel_path.strip_prefix(&prefix) {
            rest
        } else {
            continue;
        };
        if is_auto_tla_spec(local_rel, &file.abs_path) {
            specs.insert(local_rel.to_string());
        }
    }
    collect_configured_specs(workspace_root, target_root, sub, config, layout, &mut specs);
    specs.into_iter().collect()
}

fn collect_configured_specs(
    workspace_root: &Path,
    target_root: &Path,
    sub: &str,
    config: &RepoConfig,
    layout: TargetLayout,
    specs: &mut BTreeSet<String>,
) {
    for raw in &config.ts_tla_specs {
        let Some(trimmed) = normalize_configured_spec(raw) else {
            continue;
        };
        let ws_candidate = workspace_root.join(&trimmed);
        if is_regular_file(&ws_candidate)
            && normalize_rel_path(workspace_root, &ws_candidate).is_some()
            && let Some(target_rel) = normalize_rel_path(target_root, &ws_candidate)
        {
            specs.insert(target_rel);
        } else if layout == TargetLayout::SingleTarget && !sub.is_empty() {
            let local_candidate = target_root.join(&trimmed);
            if is_regular_file(&local_candidate)
                && let Some(target_rel) = normalize_rel_path(target_root, &local_candidate)
            {
                specs.insert(target_rel);
            }
        }
    }
}

/// Classifies configured `ts_tla_specs` entries into unowned workspace-root specs vs. missing/invalid paths.
#[must_use]
pub fn partition_configured_tla_specs(
    workspace_root: &Path,
    targets: &[(String, PathBuf)],
    configured: &[String],
) -> TlaPartition {
    let mut unowned = BTreeSet::new();
    let mut missing = Vec::new();
    for raw in configured {
        let trimmed_raw = raw.trim();
        if trimmed_raw.is_empty() {
            continue;
        }
        let Some(cleaned) = normalize_configured_spec(trimmed_raw) else {
            missing.push(trimmed_raw.to_string());
            continue;
        };
        let ws_candidate = workspace_root.join(&cleaned);
        let Some(ws_rel) = normalize_rel_path(workspace_root, &ws_candidate) else {
            missing.push(trimmed_raw.to_string());
            continue;
        };
        if is_regular_file(&ws_candidate) {
            let claimed = targets
                .iter()
                .any(|(_, t_root)| normalize_rel_path(t_root, &ws_candidate).is_some());
            if !claimed {
                unowned.insert(ws_rel);
            }
            continue;
        }
        if targets.len() == 1 {
            let local_candidate = targets[0].1.join(&cleaned);
            if is_regular_file(&local_candidate)
                && normalize_rel_path(&targets[0].1, &local_candidate).is_some()
            {
                continue;
            }
        }
        missing.push(trimmed_raw.to_string());
    }
    TlaPartition {
        unowned_root_specs: unowned.into_iter().collect(),
        missing_or_invalid: missing,
    }
}

/// Returns `true` when `root` has any configured `ts_tla_specs` or auto-discovered specs (honoring `exclude_dirs`).
#[must_use]
pub fn repo_has_tla_specs(root: &Path) -> bool {
    let cfg = load_repo_config(root).unwrap_or_default();
    if cfg.ts_tla_specs.iter().any(|s| !s.trim().is_empty()) {
        return true;
    }
    let discovered = WorkspaceRoots::discover_on_disk(root);
    let ts_roots = discovered.ts_roots();
    if ts_roots.is_empty() {
        return !discover_tla_specs(root, root, "", &cfg, TargetLayout::MultiTarget).is_empty();
    }
    ts_roots.iter().any(|sub| {
        let target_root = if sub.is_empty() {
            root.to_path_buf()
        } else {
            root.join(sub)
        };
        !discover_tla_specs(root, &target_root, sub, &cfg, TargetLayout::MultiTarget).is_empty()
    })
}

/// Snapshot-aware check for configured or auto-discovered `tla-ts` specs.
pub(crate) fn snapshot_has_tla_specs(
    root: &Path,
    ts_roots: &[String],
    files: &[ScannedFile],
) -> bool {
    let cfg = load_repo_config(root).unwrap_or_default();
    if cfg.ts_tla_specs.iter().any(|s| !s.trim().is_empty()) {
        return true;
    }
    if ts_roots.is_empty() {
        return !discover_tla_specs_in_snapshot(
            root,
            root,
            "",
            &cfg,
            TargetLayout::MultiTarget,
            files,
        )
        .is_empty();
    }
    ts_roots.iter().any(|sub| {
        let target_root = if sub.is_empty() {
            root.to_path_buf()
        } else {
            root.join(sub)
        };
        !discover_tla_specs_in_snapshot(
            root,
            &target_root,
            sub,
            &cfg,
            TargetLayout::MultiTarget,
            files,
        )
        .is_empty()
    })
}

/// Resolves a local or global `tla` executable for `target_root` without ever downloading from the network.
pub(crate) fn resolve_tla_binary(
    workspace_root: &Path,
    target_root: &Path,
) -> Option<(String, String)> {
    let mut candidates: Vec<String> =
        local_bin_candidates(workspace_root, target_root, "tla", BinPlatform::current())
            .into_iter()
            .filter(|p| p.is_file())
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
    candidates.push("tla".to_string());

    for bin in candidates {
        if let Some(obs) = probe_tla_bin(&bin, target_root) {
            return Some((bin, obs));
        }
    }
    None
}

/// Resolves `tla` across the workspace root, any discovered TS sub-package `node_modules/.bin/tla`, or `PATH`.
pub(crate) fn resolve_tla_binary_in_workspace(workspace_root: &Path) -> Option<(String, String)> {
    let roots = WorkspaceRoots::discover_on_disk(workspace_root);
    resolve_tla_binary_in_roots(workspace_root, roots.ts_roots())
}

/// Resolves `tla` across workspace root, pre-discovered `ts_roots`, or `PATH`.
pub(crate) fn resolve_tla_binary_in_roots(
    workspace_root: &Path,
    ts_roots: &[String],
) -> Option<(String, String)> {
    let mut seen = BTreeSet::new();
    let mut candidates = Vec::new();
    let push_local = |path: PathBuf, seen: &mut BTreeSet<String>, out: &mut Vec<String>| {
        if path.is_file() {
            let s = path.to_string_lossy().into_owned();
            if seen.insert(s.clone()) {
                out.push(s);
            }
        }
    };
    let names: &[&str] = if cfg!(windows) {
        &["tla.cmd", "tla"]
    } else {
        &["tla"]
    };
    for name in names {
        push_local(
            workspace_root.join("node_modules/.bin").join(name),
            &mut seen,
            &mut candidates,
        );
    }
    for sub in ts_roots {
        if !sub.is_empty() {
            for name in names {
                push_local(
                    workspace_root
                        .join(sub)
                        .join("node_modules/.bin")
                        .join(name),
                    &mut seen,
                    &mut candidates,
                );
            }
        }
    }
    candidates.push("tla".to_string());

    for bin in candidates {
        if let Some(obs) = probe_tla_bin(&bin, workspace_root) {
            return Some((bin, obs));
        }
    }
    None
}

fn probe_tla_bin(bin: &str, cwd: &Path) -> Option<String> {
    if let Ok(out) = run_command_bounded(bin, &["tlapm", "--version"], cwd, 4_000)
        && !out.timed_out
        && out.exit_code == Some(0)
        && let Some(line) = out
            .stdout
            .lines()
            .chain(out.stderr.lines())
            .find(|l| !l.trim().is_empty())
    {
        return Some(sanitize_terminal_text(line.trim()));
    }
    // `tla -h` prints usage and exits with status 1, matching TLC.
    if let Ok(out) = run_command_bounded(bin, &["-h"], cwd, 4_000)
        && !out.timed_out
        && (out.stdout.contains("Usage: tla") || out.stderr.contains("Usage: tla"))
    {
        return Some("tla-ts CLI".to_string());
    }
    None
}

/// Builds a failing `D2` step for missing or invalid `ts_tla_specs` entries in `deslop.toml`.
pub(crate) fn missing_specs_step(missing: &[String]) -> StepResult {
    StepResult {
        name: "ts_tla".to_string(),
        layer: Layer::RuntimeD2,
        status: Status::Fail,
        duration_ms: 0,
        summary: format!(
            "{} configured `ts_tla_specs` entry/entries in `deslop.toml` do not exist or are invalid.",
            missing.len()
        ),
        details: missing
            .iter()
            .map(|m| {
                format!("Missing or invalid spec path: '{m}' — fix or remove it in `deslop.toml`.")
            })
            .collect(),
        test_counts: None,
    }
}

/// Runs `tla-ts` model checking over `specs` at tier `Layer::RuntimeD2` with an explicit timeout.
pub(crate) fn run_tla_step_timed(
    workspace_root: &Path,
    target_root: &Path,
    specs: &[String],
    timeout_ms: u64,
) -> StepResult {
    let resolved = resolve_tla_binary(workspace_root, target_root)
        .or_else(|| resolve_tla_binary_in_workspace(workspace_root));
    let Some((bin, _obs)) = resolved else {
        return StepResult {
            name: "ts_tla".to_string(),
            layer: Layer::RuntimeD2,
            status: Status::Degraded,
            duration_ms: 0,
            summary: format!(
                "TLA-ts formal specs detected ({} file(s)), but `tla` is not installed.",
                specs.len()
            ),
            details: vec![TLA_INSTALL_HINT.to_string()],
            test_counts: None,
        };
    };

    let spec_refs: Vec<&str> = specs.iter().map(String::as_str).collect();
    let ok_summary = format!(
        "TLA-ts formally verified {} spec(s) with zero invariant or temporal violations",
        specs.len()
    );
    let fail_summary =
        "TLA-ts reported a formal invariant, deadlock, or temporal violation.".to_string();
    let mut res = run_bounded_step_timed(
        "ts_tla",
        &bin,
        &spec_refs,
        target_root,
        timeout_ms,
        &ok_summary,
        &fail_summary,
    );
    res.layer = Layer::RuntimeD2;
    res
}

fn exclude_dirs_for_target(exclude_dirs: &[String], sub: &str) -> Vec<String> {
    let clean_sub = sub.trim().trim_matches('/');
    if clean_sub.is_empty() {
        return exclude_dirs.to_vec();
    }
    let prefix = format!("{clean_sub}/");
    let mut out = Vec::new();
    for ex in exclude_dirs {
        let trimmed = ex.replace('\\', "/");
        let trimmed = trimmed.trim().trim_end_matches('/');
        if trimmed.is_empty() {
            continue;
        }
        if !trimmed.contains('/') {
            out.push(trimmed.to_string());
        } else if let Some(rest) = trimmed.strip_prefix(&prefix) {
            out.push(rest.to_string());
        }
    }
    out
}

fn normalize_configured_spec(raw: &str) -> Option<String> {
    let normalized = raw.trim().replace('\\', "/");
    let mut stripped = normalized.as_str();
    while let Some(rest) = stripped.strip_prefix("./") {
        stripped = rest;
    }
    if stripped.is_empty() {
        None
    } else {
        Some(stripped.to_string())
    }
}

fn is_regular_file(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_file())
}
