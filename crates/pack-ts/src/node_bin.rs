//! Cross-platform `node_modules/.bin` and `PATH` executable discovery for TypeScript tools.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use core_io::probe_tool;

/// Target platform convention for local `node_modules/.bin` shim names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BinPlatform {
    /// POSIX executable shims (`<tool>`).
    Posix,
    /// Windows batch shims checked before bare names (`<tool>.cmd`, `<tool>`).
    Windows,
}

impl BinPlatform {
    pub(crate) const fn current() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else {
            Self::Posix
        }
    }
}

/// Returns ordered local `node_modules/.bin` shim candidates for `tool` in `target_root` then `workspace_root`.
pub(crate) fn local_bin_candidates(
    workspace_root: &Path,
    target_root: &Path,
    tool: &str,
    platform: BinPlatform,
) -> Vec<PathBuf> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    let names: &[String] = match platform {
        BinPlatform::Windows => &[format!("{tool}.cmd"), tool.to_string()],
        BinPlatform::Posix => &[tool.to_string()],
    };
    for root in [target_root, workspace_root] {
        for name in names {
            let path = root.join("node_modules/.bin").join(name);
            if seen.insert(path.clone()) {
                out.push(path);
            }
        }
    }
    out
}

/// Resolves a TypeScript tool from `target_root/node_modules/.bin`, hoisted `workspace_root/node_modules/.bin`, or `PATH`.
pub(crate) fn resolve_node_bin(
    workspace_root: &Path,
    target_root: &Path,
    tool: &str,
    version_arg: &str,
) -> Option<(String, String)> {
    let mut candidates: Vec<String> =
        local_bin_candidates(workspace_root, target_root, tool, BinPlatform::current())
            .into_iter()
            .filter(|p| p.is_file())
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
    candidates.push(tool.to_string());

    for bin in candidates {
        if let Some(obs) = probe_tool(&bin, version_arg, target_root) {
            return Some((bin, obs));
        }
    }
    None
}

/// Resolves a TypeScript tool across workspace root, any discovered TS sub-package `node_modules/.bin`, or `PATH`.
pub(crate) fn resolve_node_bin_in_workspace(
    workspace_root: &Path,
    ts_roots: &[String],
    tool: &str,
    version_arg: &str,
) -> Option<(String, String)> {
    let mut seen = BTreeSet::new();
    let mut candidates = Vec::new();
    let names: &[String] = match BinPlatform::current() {
        BinPlatform::Windows => &[format!("{tool}.cmd"), tool.to_string()],
        BinPlatform::Posix => &[tool.to_string()],
    };
    for name in names {
        let root_bin = workspace_root.join("node_modules/.bin").join(name);
        if root_bin.is_file() {
            let s = root_bin.to_string_lossy().into_owned();
            if seen.insert(s.clone()) {
                candidates.push(s);
            }
        }
    }
    for sub in ts_roots {
        if sub.is_empty() {
            continue;
        }
        for name in names {
            let sub_bin = workspace_root
                .join(sub)
                .join("node_modules/.bin")
                .join(name);
            if sub_bin.is_file() {
                let s = sub_bin.to_string_lossy().into_owned();
                if seen.insert(s.clone()) {
                    candidates.push(s);
                }
            }
        }
    }
    candidates.push(tool.to_string());

    for bin in candidates {
        if let Some(obs) = probe_tool(&bin, version_arg, workspace_root) {
            return Some((bin, obs));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_candidates_check_cmd_shim_and_target_before_workspace() {
        let ws = Path::new("/repo");
        let target = Path::new("/repo/apps/web");
        let win = local_bin_candidates(ws, target, "oxlint", BinPlatform::Windows);
        assert_eq!(
            win,
            vec![
                PathBuf::from("/repo/apps/web/node_modules/.bin/oxlint.cmd"),
                PathBuf::from("/repo/apps/web/node_modules/.bin/oxlint"),
                PathBuf::from("/repo/node_modules/.bin/oxlint.cmd"),
                PathBuf::from("/repo/node_modules/.bin/oxlint"),
            ]
        );
        let same = local_bin_candidates(ws, ws, "tsc", BinPlatform::Posix);
        assert_eq!(same, vec![PathBuf::from("/repo/node_modules/.bin/tsc")]);
    }
}
