//! Environment diagnostics (`run_doctor`), project initialization (`run_init`), and pack selection.

use std::fs;
use std::path::Path;

use core_contract::config::load_repo_config;
use core_contract::types::{Lang, RepoConfig};
use core_io::atomic_write;
use core_scanner::workspace_roots::WorkspaceSnapshot;

use crate::pack::{DoctorCheck, InitAction, InitExecutable, LanguagePack, ProbeLevel};
use crate::step_exec::snapshot_has_gha_workflows;

/// Apply mode for `deslop init`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApplyMode {
    /// Preview actions without modifying files on disk.
    DryRun,
    /// Atomically write starter configs and hooks to disk.
    Apply,
}

/// Runs environment and toolchain diagnostic probes concurrently via `std::thread::scope`.
#[must_use]
pub fn run_doctor(root: &Path, packs: &[&dyn LanguagePack]) -> Vec<DoctorCheck> {
    let config = load_repo_config(root).unwrap_or_default();
    let snapshot = WorkspaceSnapshot::discover(root, &config);
    let enabled = select_packs_in_snapshot(root, &config, Some(&snapshot), None, packs);
    let mut all_checks = Vec::new();
    std::thread::scope(|scope| {
        let snap_ref = &snapshot;
        let handles: Vec<_> = enabled
            .iter()
            .map(|pack| scope.spawn(move || pack.doctor_probes_in_snapshot(root, snap_ref)))
            .collect();
        for handle in handles {
            if let Ok(list) = handle.join() {
                all_checks.extend(list);
            }
        }
    });
    if snapshot_has_gha_workflows(&snapshot) {
        all_checks.push(match core_io::probe_tool("zizmor", "--version", root) {
            Some(ver) => DoctorCheck {
                name: "zizmor".to_string(),
                level: ProbeLevel::Healthy,
                observation: ver,
                action: String::new(),
            },
            None => DoctorCheck {
                name: "zizmor".to_string(),
                level: ProbeLevel::Degraded,
                observation: "not installed".to_string(),
                action: "Install `zizmor` (`brew install zizmor` or `cargo install zizmor --locked`) for PrePr workflow security audits.".to_string(),
            },
        });
    }
    all_checks
}

/// Plans or writes starter configuration files and git hooks across detected packs.
///
/// # Errors
/// Returns an error if writing an initialized file or hook fails.
pub fn run_init(
    root: &Path,
    mode: ApplyMode,
    packs: &[&dyn LanguagePack],
) -> Result<Vec<InitAction>, String> {
    let config = load_repo_config(root)?;
    let snapshot = WorkspaceSnapshot::discover(root, &config);
    let enabled = select_packs_in_snapshot(root, &config, Some(&snapshot), None, packs);
    let mut actions = Vec::new();
    for pack in enabled {
        actions.extend(pack.init_actions(root));
    }

    if mode == ApplyMode::Apply {
        for action in &actions {
            if action.disposition == "keep" {
                continue;
            }
            let target = root.join(&action.rel_path);
            atomic_write(&target, action.content.as_bytes()).map_err(|err| {
                format!(
                    "Failed writing initialized file '{}': {err}.",
                    target.display()
                )
            })?;
            #[cfg(unix)]
            if action.executable == InitExecutable::Script {
                use std::os::unix::fs::PermissionsExt;
                let perms = fs::Permissions::from_mode(0o755);
                fs::set_permissions(&target, perms).map_err(|err| {
                    format!(
                        "Wrote '{}', but failed marking it executable: {err}.",
                        target.display()
                    )
                })?;
            }
        }
    }

    Ok(actions)
}

pub(crate) fn select_packs_in_snapshot<'a>(
    root: &Path,
    config: &RepoConfig,
    snapshot: Option<&WorkspaceSnapshot>,
    lang_filter: Option<Lang>,
    packs: &[&'a dyn LanguagePack],
) -> Vec<&'a dyn LanguagePack> {
    packs
        .iter()
        .copied()
        .filter(|pack| {
            if let Some(target) = lang_filter {
                return pack.lang() == target;
            }
            if !config.languages.is_empty() {
                return config.languages.contains(&pack.lang());
            }
            if let Some(snap) = snapshot {
                pack.detect_in_snapshot(root, snap)
            } else {
                pack.detect(root)
            }
        })
        .collect()
}
