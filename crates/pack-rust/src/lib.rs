//! Flagship Rust verification pack: 36 fast D0 static rules, lockfile/timing analysis, D1 build gate, doctor, and init.

pub mod build_gate;
pub mod crate_context;
mod crate_guides;
pub mod deps;
pub mod doctor_init;
pub mod local_api;
pub mod rules_catalog;
mod scan_checks;
mod scan_idioms;
pub mod scan_manifest;
pub mod scan_source;
pub mod strip;
pub mod timings;

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use core_contract::fs_util::probe_tool;
use core_contract::hash::fnv1a_64_hex;
use core_contract::types::{CodeAssumptions, Finding, Lang, RuleSpec, StepResult};
use core_runner::pack::{DoctorCheck, GateContext, InitAction, LanguagePack, ScanContext};

/// Zero-dependency Rust verification pack.
#[derive(Debug, Clone, Copy, Default)]
pub struct RustPack;

impl LanguagePack for RustPack {
    fn lang(&self) -> Lang {
        Lang::Rust
    }

    fn rules(&self) -> &'static [RuleSpec] {
        rules_catalog::RUST_RULES
    }

    fn detect(&self, root: &Path) -> bool {
        root.join("Cargo.toml").is_file()
    }

    fn scan_static(&self, ctx: &ScanContext<'_>) -> Vec<Finding> {
        let mut findings = scan_source::scan_rust_sources(ctx.root, ctx.files);
        findings.extend(scan_manifest::scan_cargo_manifests(ctx.root, ctx.files));
        findings
    }

    fn collect_assumptions(&self, ctx: &ScanContext<'_>) -> CodeAssumptions {
        scan_source::collect_rust_assumptions(ctx.files)
    }

    fn collect_provenance(
        &self,
        root: &Path,
    ) -> (BTreeMap<String, String>, BTreeMap<String, String>) {
        let mut tools = BTreeMap::new();
        if let Some(rustc) = probe_tool("rustc", "--version", root) {
            tools.insert("rustc".to_string(), rustc);
        }
        if let Some(cargo) = probe_tool("cargo", "--version", root) {
            tools.insert("cargo".to_string(), cargo);
        }
        let mut locks = BTreeMap::new();
        let lock_path = root.join("Cargo.lock");
        if let Ok(bytes) = fs::read(&lock_path) {
            locks.insert("Cargo.lock".to_string(), fnv1a_64_hex(&bytes));
        }
        (tools, locks)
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
}
