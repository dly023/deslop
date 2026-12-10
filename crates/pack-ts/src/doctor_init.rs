//! TypeScript toolchain probes (`deslop doctor`) and starter config (`deslop init`).

use std::path::Path;

use core_contract::fs_util::probe_tool;
use core_runner::pack::{DoctorCheck, InitAction, InitExecutable, ProbeLevel};

/// Probes Node/Bun runtimes and TS static tooling concurrently.
#[must_use]
pub fn probe_ts_environment(root: &Path) -> Vec<DoctorCheck> {
    let mut checks = Vec::new();
    std::thread::scope(|scope| {
        let h_bun = scope.spawn(|| probe_opt("bun", "--version", root, "https://bun.sh"));
        let h_node = scope.spawn(|| probe_opt("node", "--version", root, "https://nodejs.org"));
        let h_tsc = scope.spawn(|| probe_opt("tsc", "--version", root, "bun add -d typescript"));
        let h_ox = scope.spawn(|| probe_opt("oxlint", "--version", root, "bun add -d oxlint"));
        let h_biome =
            scope.spawn(|| probe_opt("biome", "--version", root, "bun add -d @biomejs/biome"));
        let h_knip = scope.spawn(|| probe_opt("knip", "--version", root, "bun add -d knip"));

        for h in [h_bun, h_node, h_tsc, h_ox, h_biome, h_knip] {
            if let Ok(c) = h.join() {
                checks.push(c);
            }
        }
    });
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
