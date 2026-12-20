//! Flagship Rust verification pack: 36 fast D0 static rules, lockfile/timing analysis, D1 build gate, doctor, and init.

mod ast;
pub mod build_gate;
pub mod crate_context;
mod crate_guides;
pub mod deps;
pub mod doctor_init;
pub mod local_api;
pub mod rules_catalog;
pub mod scan;
pub mod strip;
pub mod timings;

pub use scan::{manifest as scan_manifest, source as scan_source};

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use core_contract::hash::fnv1a_64_hex;
use core_contract::types::{Lang, RuleProbe, RuleSpec, StepResult};
use core_io::probe_tool;
use core_runner::pack::{
    DoctorCheck, GateContext, InitAction, LanguagePack, PackCapabilityOutput, PackScan,
    PackageContextMode, PackageContextRequest, ScanContext,
};
use core_scanner::workspace_roots::{WorkspaceRoots, WorkspaceSnapshot};

/// Rust verification pack.
#[derive(Debug, Clone, Copy, Default)]
pub struct RustPack;

fn rust_provenance_from_roots(
    root: &Path,
    rust_roots: &[String],
) -> (BTreeMap<String, String>, BTreeMap<String, String>) {
    let mut tools = BTreeMap::new();
    if let Some(rustc) = probe_tool("rustc", "--version", root) {
        tools.insert("rustc".to_string(), rustc);
    }
    if let Some(cargo) = probe_tool("cargo", "--version", root) {
        tools.insert("cargo".to_string(), cargo);
    }
    let mut locks = BTreeMap::new();
    for sub in rust_roots {
        let lock_path = if sub.is_empty() {
            root.join("Cargo.lock")
        } else {
            root.join(sub).join("Cargo.lock")
        };
        if let Ok(bytes) = fs::read(&lock_path) {
            let key = if sub.is_empty() {
                "Cargo.lock".to_string()
            } else {
                format!("{sub}/Cargo.lock")
            };
            locks.insert(key, fnv1a_64_hex(&bytes));
        }
    }
    (tools, locks)
}

impl LanguagePack for RustPack {
    fn lang(&self) -> Lang {
        Lang::Rust
    }

    fn rules(&self) -> &'static [RuleSpec] {
        rules_catalog::RUST_RULES
    }

    fn rule_probes(&self) -> &'static [RuleProbe] {
        rules_catalog::RUST_PROBES
    }

    fn detect(&self, root: &Path) -> bool {
        root.join("Cargo.toml").is_file()
            || !WorkspaceRoots::discover_on_disk(root)
                .rust_roots()
                .is_empty()
    }

    fn detect_in_snapshot(&self, root: &Path, snapshot: &WorkspaceSnapshot) -> bool {
        root.join("Cargo.toml").is_file() || !snapshot.roots().rust_roots().is_empty()
    }

    fn scan_static(&self, ctx: &ScanContext<'_>) -> PackScan {
        let mut scan = scan::source::scan_rust_sources(ctx.root, ctx.files);
        scan.findings
            .extend(scan::manifest::scan_cargo_manifests(ctx.root, ctx.files));
        scan.findings
            .extend(ast::dup_helper::scan_duplicate_rust_helpers(
                ctx.files,
                ctx.all_files,
            ));
        scan
    }

    fn collect_provenance(
        &self,
        root: &Path,
    ) -> (BTreeMap<String, String>, BTreeMap<String, String>) {
        let roots = WorkspaceRoots::discover_on_disk(root);
        rust_provenance_from_roots(root, roots.rust_roots())
    }

    fn collect_provenance_in_snapshot(
        &self,
        root: &Path,
        snapshot: &WorkspaceSnapshot,
    ) -> (BTreeMap<String, String>, BTreeMap<String, String>) {
        rust_provenance_from_roots(root, snapshot.roots().rust_roots())
    }

    fn run_build_steps(&self, ctx: &GateContext<'_>) -> Vec<StepResult> {
        build_gate::run_rust_build_steps(ctx)
    }

    fn doctor_probes(&self, root: &Path) -> Vec<DoctorCheck> {
        doctor_init::probe_rust_environment(root)
    }

    fn init_actions(&self, root: &Path) -> Vec<InitAction> {
        doctor_init::plan_rust_init(root)
    }

    fn analyze_dependencies(&self, root: &Path) -> Option<Result<PackCapabilityOutput, String>> {
        Some(deps::analyze_cargo_lock(root).map(|rep| {
            let structured = rep.into_json_value();
            PackCapabilityOutput {
                text: format!("{structured:#}\n"),
                structured,
            }
        }))
    }

    fn inspect_package_context(
        &self,
        root: &Path,
        req: PackageContextRequest<'_>,
    ) -> Option<Result<PackCapabilityOutput, String>> {
        if let Some(crate_name) = req.package_name {
            return Some(
                crate_context::inspect_crate_surface(root, crate_name).map(|api| {
                    PackCapabilityOutput {
                        text: api.render_markdown(),
                        structured: api.to_json_value(),
                    }
                }),
            );
        }
        let res = match req.mode {
            PackageContextMode::WriteArtifact => {
                crate_context::write_crate_context(root).map(|(rep, p)| (rep, Some(p)))
            }
            PackageContextMode::ReadOnly => {
                crate_context::build_crate_context(root).map(|rep| (rep, None))
            }
        };
        Some(res.map(|(rep, written_path)| PackCapabilityOutput {
            structured: rep.to_json_value(written_path.as_deref()),
            text: rep.markdown,
        }))
    }
}
