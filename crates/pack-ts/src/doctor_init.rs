//! TypeScript toolchain probes (`deslop doctor`) and starter config (`deslop init`).

use std::path::Path;

use core_io::probe_tool;
use core_runner::pack::{DoctorCheck, InitAction, InitExecutable, ProbeLevel};
use core_scanner::walker::ScannedFile;
use core_scanner::workspace_roots::WorkspaceRoots;

use crate::node_bin::resolve_node_bin_in_workspace;

/// Probes Node/Bun runtimes and TS static tooling concurrently.
#[must_use]
pub fn probe_ts_environment(root: &Path) -> Vec<DoctorCheck> {
    let roots = WorkspaceRoots::discover_on_disk(root);
    probe_ts_environment_in_roots(root, roots.ts_roots(), None)
}

/// Snapshot-aware probe for Node/Bun runtimes and local/hoisted/PATH TS tooling.
#[must_use]
pub(crate) fn probe_ts_environment_in_roots(
    root: &Path,
    ts_roots: &[String],
    files: Option<&[ScannedFile]>,
) -> Vec<DoctorCheck> {
    let mut checks = Vec::new();
    std::thread::scope(|scope| {
        let h_bun = scope.spawn(|| probe_opt("bun", "--version", root, "https://bun.sh"));
        let h_node = scope.spawn(|| probe_opt("node", "--version", root, "https://nodejs.org"));
        let h_tsc = scope
            .spawn(|| probe_node_opt(root, ts_roots, "tsc", "--version", "bun add -d typescript"));
        let h_ox = scope
            .spawn(|| probe_node_opt(root, ts_roots, "oxlint", "--version", "bun add -d oxlint"));
        let h_biome = scope.spawn(|| {
            probe_node_opt(
                root,
                ts_roots,
                "biome",
                "--version",
                "bun add -d @biomejs/biome",
            )
        });
        let h_knip =
            scope.spawn(|| probe_node_opt(root, ts_roots, "knip", "--version", "bun add -d knip"));

        for h in [h_bun, h_node, h_tsc, h_ox, h_biome, h_knip] {
            if let Ok(c) = h.join() {
                checks.push(c);
            }
        }
    });
    let has_tla = if let Some(list) = files {
        crate::tla::snapshot_has_tla_specs(root, ts_roots, list)
    } else {
        crate::tla::repo_has_tla_specs(root)
    };
    if has_tla {
        checks.push(match crate::tla::resolve_tla_binary_in_roots(root, ts_roots) {
            Some((_bin, obs)) => DoctorCheck {
                name: "tla".to_string(),
                level: ProbeLevel::Healthy,
                observation: obs,
                action: String::new(),
            },
            None => DoctorCheck {
                name: "tla".to_string(),
                level: ProbeLevel::Degraded,
                observation: "not installed".to_string(),
                action: "Install optional TypeScript model checker `tla` via `bun add -d tla` (or `npm install -D tla`).".to_string(),
            },
        });
    }
    checks
}

/// Proposes starter `deslop.toml` settings when initializing a TypeScript repo without one.
#[must_use]
pub fn plan_ts_init(root: &Path) -> Vec<InitAction> {
    let exists = root.join("deslop.toml").is_file();
    vec![InitAction {
        rel_path: "deslop.toml".to_string(),
        purpose: "Configures deslop TypeScript checks, production line budget, and wire contracts.".to_string(),
        disposition: if exists {
            "keep".to_string()
        } else {
            "create".to_string()
        },
        content: "languages = [\"typescript\"]\nmax_prod_file_lines = 450\nexclude_dirs = [\"dist\", \"build\"]\ndisabled_rules = []\n".to_string(),
        executable: InitExecutable::Regular,
    }]
}

fn probe_opt(cmd: &str, arg: &str, root: &Path, install: &str) -> DoctorCheck {
    match probe_tool(cmd, arg, root) {
        Some(v) => DoctorCheck {
            name: cmd.to_string(),
            level: ProbeLevel::Healthy,
            observation: v,
            action: String::new(),
        },
        None => DoctorCheck {
            name: cmd.to_string(),
            level: ProbeLevel::Degraded,
            observation: "not installed".to_string(),
            action: format!("Install optional TypeScript tool `{cmd}` via `{install}`."),
        },
    }
}

fn probe_node_opt(
    root: &Path,
    ts_roots: &[String],
    cmd: &str,
    arg: &str,
    install: &str,
) -> DoctorCheck {
    match resolve_node_bin_in_workspace(root, ts_roots, cmd, arg) {
        Some((_bin, v)) => DoctorCheck {
            name: cmd.to_string(),
            level: ProbeLevel::Healthy,
            observation: v,
            action: String::new(),
        },
        None => DoctorCheck {
            name: cmd.to_string(),
            level: ProbeLevel::Degraded,
            observation: "not installed".to_string(),
            action: format!("Install optional TypeScript tool `{cmd}` via `{install}`."),
        },
    }
}
