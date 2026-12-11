//! Environment diagnostics (`deslop doctor`) and dry-run-first starter setup (`deslop init`) for Rust.

use std::fs;
use std::path::Path;

use core_io::{probe_tool, run_command_bounded};
use core_runner::pack::{DoctorCheck, InitAction, InitExecutable, ProbeLevel};

/// Probes Rust toolchain binaries and checks for conflicting `RUSTC_WRAPPER` settings.
#[must_use]
pub fn probe_rust_environment(root: &Path) -> Vec<DoctorCheck> {
    let mut checks = Vec::new();

    std::thread::scope(|scope| {
        let h_rustc = scope.spawn(|| {
            probe_required(
                "rustc",
                "--version",
                root,
                "Install Rust via https://rustup.rs",
            )
        });
        let h_cargo = scope
            .spawn(|| probe_required("cargo", "--version", root, "Install Cargo alongside rustup"));
        let h_fmt = scope
            .spawn(|| probe_optional("rustfmt", "--version", root, "rustup component add rustfmt"));
        let h_clippy = scope.spawn(|| {
            probe_optional(
                "cargo-clippy",
                "--version",
                root,
                "rustup component add clippy",
            )
        });
        let h_deny = scope.spawn(|| {
            probe_optional(
                "cargo-deny",
                "--version",
                root,
                "cargo install cargo-deny --locked",
            )
        });
        let h_machete = scope.spawn(|| {
            probe_optional(
                "cargo-machete",
                "--version",
                root,
                "cargo install cargo-machete --locked",
            )
        });
        let h_deslop_please = scope.spawn(|| {
            let ok = run_command_bounded("deslop-please", &["--help"], root, 3_000)
                .is_ok_and(|o| o.exit_code == Some(0));
            if ok {
                DoctorCheck {
                    name: "deslop-please".to_string(),
                    level: ProbeLevel::Healthy,
                    observation: "available on PATH".to_string(),
                    action: String::new(),
                }
            } else {
                DoctorCheck {
                    name: "deslop-please".to_string(),
                    level: ProbeLevel::Degraded,
                    observation: "not installed".to_string(),
                    action: "Install via `cargo install deslop-please --locked` for deep module-cycle and field-leak checks.".to_string(),
                }
            }
        });
        let h_ra = scope.spawn(|| {
            probe_optional(
                "rust-analyzer",
                "--version",
                root,
                "rustup component add rust-analyzer",
            )
        });
        let h_wrapper = scope.spawn(|| check_rustc_wrapper_conflict(root));
        let h_worktree = scope.spawn(|| check_worktree_and_build_cache(root));

        for handle in [
            h_rustc,
            h_cargo,
            h_fmt,
            h_clippy,
            h_deny,
            h_machete,
            h_deslop_please,
            h_ra,
            h_wrapper,
            h_worktree,
        ] {
            if let Ok(item) = handle.join() {
                checks.push(item);
            }
        }
    });

    if crate::build_gate::repo_has_kani_proofs(root) {
        checks.push(probe_optional(
            "cargo-kani",
            "--version",
            root,
            "cargo install --locked kani-verifier && cargo kani setup",
        ));
    }

    checks
}

/// Proposes starter config files and git hooks for a Rust repository.
#[must_use]
pub fn plan_rust_init(root: &Path) -> Vec<InitAction> {
    let candidates = [
        (
            "clippy.toml",
            "Enforces zero raw boolean parameters while permitting unwrap/expect/print inside unit tests.",
            "max-fn-params-bools = 0\nallow-unwrap-in-tests = true\nallow-expect-in-tests = true\nallow-print-in-tests = true\n",
            InitExecutable::Regular,
        ),
        (
            "deny.toml",
            "Restricts dependencies to permissive licenses and flags multiple versions or unknown registries.",
            "[graph]\nall-features = true\n\n[advisories]\nversion = 2\nyanked = \"warn\"\n\n[licenses]\nversion = 2\nallow = [\"MIT\", \"Apache-2.0\", \"BSD-2-Clause\", \"BSD-3-Clause\", \"ISC\", \"Unicode-3.0\", \"Zlib\"]\n\n[bans]\nmultiple-versions = \"warn\"\nwildcards = \"deny\"\nallow-wildcard-paths = true\n",
            InitExecutable::Regular,
        ),
        (
            "deslop.toml",
            "Configures deslop languages, max production file lines, and module layer order.",
            "languages = [\"rust\"]\nmax_prod_file_lines = 500\nlayer_order = [\"core\", \"pack\", \"ai\", \"cli\", \"mcp\"]\nexclude_dirs = []\ndisabled_rules = []\n",
            InitExecutable::Regular,
        ),
        (
            ".deslop/rust-lints.toml",
            "Idiomatic [workspace.lints] starter snippet (paste into Cargo.toml) enforcing #[expect], SAFETY comments, and zero unwrap/transmute.",
            STARTER_RUST_LINTS_TOML,
            InitExecutable::Regular,
        ),
        (
            ".deslop/hooks/post-edit.sh",
            "Sub-second D0 check hook runnable by agents after editing Rust files.",
            "#!/bin/sh\nset -eu\ndeslop check --changed --strict\n",
            InitExecutable::Script,
        ),
    ];

    candidates
        .into_iter()
        .map(|(rel_path, purpose, content, executable)| {
            let exists = root.join(rel_path).is_file();
            InitAction {
                rel_path: rel_path.to_string(),
                purpose: purpose.to_string(),
                disposition: if exists {
                    "keep".to_string()
                } else {
                    "create".to_string()
                },
                content: content.to_string(),
                executable,
            }
        })
        .collect()
}

fn probe_required(cmd: &str, arg: &str, root: &Path, fix: &str) -> DoctorCheck {
    match probe_tool(cmd, arg, root) {
        Some(ver) => DoctorCheck {
            name: cmd.to_string(),
            level: ProbeLevel::Healthy,
            observation: ver,
            action: String::new(),
        },
        None => DoctorCheck {
            name: cmd.to_string(),
            level: ProbeLevel::Blocking,
            observation: "missing from PATH".to_string(),
            action: format!("Required tool '{cmd}' is missing. {fix}."),
        },
    }
}

fn probe_optional(cmd: &str, arg: &str, root: &Path, install: &str) -> DoctorCheck {
    match probe_tool(cmd, arg, root) {
        Some(ver) => DoctorCheck {
            name: cmd.to_string(),
            level: ProbeLevel::Healthy,
            observation: ver,
            action: String::new(),
        },
        None => DoctorCheck {
            name: cmd.to_string(),
            level: ProbeLevel::Degraded,
            observation: "not installed".to_string(),
            action: format!(
                "Optional tool '{cmd}' is missing; install with `{install}` so full gates pass cleanly."
            ),
        },
    }
}

fn check_rustc_wrapper_conflict(root: &Path) -> DoctorCheck {
    let env_val = std::env::var("RUSTC_WRAPPER")
        .ok()
        .filter(|s| !s.is_empty());
    let proj_val = read_rustc_wrapper(&root.join(".cargo/config.toml"));
    let home_val = std::env::var_os("HOME")
        .map(std::path::PathBuf::from)
        .and_then(|h| read_rustc_wrapper(&h.join(".cargo/config.toml")));

    match (env_val, proj_val, home_val) {
        (Some(env_w), Some(proj_w), _) if env_w != proj_w => DoctorCheck {
            name: "rustc_wrapper".to_string(),
            level: ProbeLevel::Blocking,
            observation: format!("conflict: env RUSTC_WRAPPER='{env_w}' vs .cargo/config.toml '{proj_w}'"),
            action: "Unset RUSTC_WRAPPER in your shell or align .cargo/config.toml so Cargo does not thrash incremental caches.".to_string(),
        },
        (_, Some(proj_w), Some(home_w)) if proj_w != home_w => DoctorCheck {
            name: "rustc_wrapper".to_string(),
            level: ProbeLevel::Degraded,
            observation: format!("differs: project '{proj_w}' vs ~/.cargo/config.toml '{home_w}'"),
            action: "Align build.rustc-wrapper between project and global Cargo config if builds recompile unexpectedly.".to_string(),
        },
        (Some(w), _, _) | (_, Some(w), _) | (_, _, Some(w)) => {
            if !wrapper_executable_exists(&w, root) {
                DoctorCheck {
                    name: "rustc_wrapper".to_string(),
                    level: ProbeLevel::Blocking,
                    observation: format!("configured '{w}' was not found on PATH"),
                    action: format!(
                        "Install `{w}` or unset `RUSTC_WRAPPER` / remove `rustc-wrapper` from Cargo config so `cargo` builds can invoke rustc."
                    ),
                }
            } else {
                DoctorCheck {
                    name: "rustc_wrapper".to_string(),
                    level: ProbeLevel::Healthy,
                    observation: format!("consistent ({w})"),
                    action: String::new(),
                }
            }
        }
        (None, None, None) => DoctorCheck {
            name: "rustc_wrapper".to_string(),
            level: ProbeLevel::Healthy,
            observation: "none configured (clean)".to_string(),
            action: String::new(),
        },
    }
}

const STARTER_RUST_LINTS_TOML: &str = "\
# Idiomatic Rust lints starter (paste [lints.*] or [workspace.lints.*] into Cargo.toml)
[workspace.lints.rust]
unsafe_code = \"forbid\"
unsafe_op_in_unsafe_fn = \"deny\"
missing_debug_implementations = \"warn\"
unreachable_pub = \"warn\"

[workspace.lints.clippy]
unwrap_used = \"deny\"
expect_used = \"deny\"
panic = \"deny\"
panic_in_result_fn = \"deny\"
allow_attributes = \"deny\"
allow_attributes_without_reason = \"deny\"
await_holding_lock = \"deny\"
fn_params_excessive_bools = \"deny\"
struct_excessive_bools = \"deny\"
clone_on_ref_ptr = \"deny\"
rc_buffer = \"deny\"
string_add = \"warn\"
missing_errors_doc = \"warn\"
missing_panics_doc = \"warn\"
";

fn wrapper_executable_exists(wrapper: &str, root: &Path) -> bool {
    let p = Path::new(wrapper);
    if p.is_absolute() || wrapper.contains('/') {
        return p.is_file();
    }
    probe_tool(wrapper, "--version", root).is_some()
        || run_command_bounded("which", &[wrapper], root, 2_000)
            .is_ok_and(|o| o.exit_code == Some(0))
}

fn check_worktree_and_build_cache(root: &Path) -> DoctorCheck {
    let worktree_count =
        run_command_bounded("git", &["worktree", "list", "--porcelain"], root, 3_000)
            .ok()
            .filter(|o| o.exit_code == Some(0))
            .map_or(0, |o| {
                o.stdout
                    .lines()
                    .filter(|l| l.starts_with("worktree "))
                    .count()
            });
    let shared_target = std::env::var("CARGO_TARGET_DIR")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| read_cargo_config_key(&root.join(".cargo/config.toml"), "target-dir"));
    let kache = probe_tool("kache", "--version", root);
    let sccache = probe_tool("sccache", "--version", root);

    if worktree_count > 1 && shared_target.is_some() {
        return DoctorCheck {
            name: "worktree_cache".to_string(),
            level: ProbeLevel::Degraded,
            observation: format!(
                "{worktree_count} git worktrees share CARGO_TARGET_DIR ({})",
                shared_target.unwrap_or_default()
            ),
            action: "Use per-worktree `target/` dirs and `kache` (`cargo install kache --locked && kache init`) to avoid Cargo file-lock contention and duplicate builds across agent worktrees.".to_string(),
        };
    }

    if worktree_count > 1 && kache.is_none() && sccache.is_none() {
        return DoctorCheck {
            name: "worktree_cache".to_string(),
            level: ProbeLevel::Degraded,
            observation: format!("{worktree_count} git worktrees detected without kache or sccache"),
            action: "Install `kache` (`cargo install kache --locked && kache init`) to reuse artifacts across agent worktrees via copy-on-write clones.".to_string(),
        };
    }

    let cache_note = match (kache, sccache) {
        (Some(k), _) => format!("kache ready ({k})"),
        (None, Some(s)) => format!("sccache ready ({s})"),
        (None, None) => "single-worktree local target/".to_string(),
    };
    DoctorCheck {
        name: "worktree_cache".to_string(),
        level: ProbeLevel::Healthy,
        observation: format!("{} worktree(s), {cache_note}", worktree_count.max(1)),
        action: String::new(),
    }
}

fn read_cargo_config_key(path: &Path, target_key: &str) -> Option<String> {
    let raw = fs::read_to_string(path).ok()?;
    for line in raw.lines() {
        let clean = line.split('#').next().unwrap_or("").trim();
        if let Some((k, v)) = clean.split_once('=')
            && k.trim() == target_key
        {
            return Some(v.trim().trim_matches('"').trim_matches('\'').to_string());
        }
    }
    None
}

fn read_rustc_wrapper(path: &Path) -> Option<String> {
    read_cargo_config_key(path, "rustc-wrapper")
}
