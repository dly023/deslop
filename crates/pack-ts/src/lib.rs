//! TypeScript verification pack: 11 fast D0 static rules, D1 tooling gate, doctor, and init.

pub mod arch_boundary;
pub(crate) mod ast;
pub mod build_gate;
pub mod doctor_init;
pub(crate) mod dup_helper;
pub(crate) mod node_bin;
pub mod rules_catalog;
pub mod scan_source;
pub mod strip;
pub mod tla;

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use core_contract::hash::fnv1a_64_hex;
use core_contract::types::{Lang, RuleProbe, RuleSpec, StepResult};
use core_io::probe_tool;
use core_runner::pack::{
    DoctorCheck, GateContext, InitAction, LanguagePack, PackScan, ScanContext,
};
use core_scanner::workspace_roots::{WorkspaceRoots, WorkspaceSnapshot};

/// TypeScript verification pack.
#[derive(Debug, Clone, Copy, Default)]
pub struct TypeScriptPack;

fn ts_provenance_from_roots(
    root: &Path,
    ts_roots: &[String],
    files: Option<&[core_scanner::walker::ScannedFile]>,
) -> (BTreeMap<String, String>, BTreeMap<String, String>) {
    let mut tools = BTreeMap::new();
    if let Some(bun) = probe_tool("bun", "--version", root) {
        tools.insert("bun".to_string(), bun);
    }
    if let Some(node) = probe_tool("node", "--version", root) {
        tools.insert("node".to_string(), node);
    }
    let has_tla = if let Some(list) = files {
        tla::snapshot_has_tla_specs(root, ts_roots, list)
    } else {
        tla::repo_has_tla_specs(root)
    };
    if has_tla && let Some((_bin, ver)) = tla::resolve_tla_binary_in_roots(root, ts_roots) {
        tools.insert("tla".to_string(), ver);
    }
    let mut locks = BTreeMap::new();
    for sub in ts_roots {
        let sub_root = if sub.is_empty() {
            root.to_path_buf()
        } else {
            root.join(sub)
        };
        for lock_name in ["bun.lock", "package-lock.json", "pnpm-lock.yaml"] {
            if let Ok(bytes) = fs::read(sub_root.join(lock_name)) {
                let key = if sub.is_empty() {
                    lock_name.to_string()
                } else {
                    format!("{sub}/{lock_name}")
                };
                locks.insert(key, fnv1a_64_hex(&bytes));
            }
        }
    }
    (tools, locks)
}

impl LanguagePack for TypeScriptPack {
    fn lang(&self) -> Lang {
        Lang::TypeScript
    }

    fn rules(&self) -> &'static [RuleSpec] {
        rules_catalog::TS_RULES
    }

    fn rule_probes(&self) -> &'static [RuleProbe] {
        rules_catalog::TS_PROBES
    }

    fn detect(&self, root: &Path) -> bool {
        !WorkspaceRoots::discover_on_disk(root).ts_roots().is_empty()
    }

    fn detect_in_snapshot(&self, _root: &Path, snapshot: &WorkspaceSnapshot) -> bool {
        !snapshot.roots().ts_roots().is_empty()
    }

    fn scan_static(&self, ctx: &ScanContext<'_>) -> PackScan {
        let mut scan = scan_source::scan_ts_sources(ctx.files);
        scan.findings
            .extend(arch_boundary::check_ts_arch_boundaries(
                ctx.files,
                &ctx.config.ts_layer_order,
            ));
        scan.findings.extend(dup_helper::scan_duplicate_ts_helpers(
            ctx.root,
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
        ts_provenance_from_roots(root, roots.ts_roots(), None)
    }

    fn collect_provenance_in_snapshot(
        &self,
        root: &Path,
        snapshot: &WorkspaceSnapshot,
    ) -> (BTreeMap<String, String>, BTreeMap<String, String>) {
        ts_provenance_from_roots(root, snapshot.roots().ts_roots(), Some(snapshot.files()))
    }

    fn run_build_steps(&self, ctx: &GateContext<'_>) -> Vec<StepResult> {
        build_gate::run_ts_build_steps(ctx)
    }

    fn doctor_probes(&self, root: &Path) -> Vec<DoctorCheck> {
        let roots = WorkspaceRoots::discover_on_disk(root);
        doctor_init::probe_ts_environment_in_roots(root, roots.ts_roots(), None)
    }

    fn doctor_probes_in_snapshot(
        &self,
        root: &Path,
        snapshot: &WorkspaceSnapshot,
    ) -> Vec<DoctorCheck> {
        doctor_init::probe_ts_environment_in_roots(
            root,
            snapshot.roots().ts_roots(),
            Some(snapshot.files()),
        )
    }

    fn init_actions(&self, root: &Path) -> Vec<InitAction> {
        doctor_init::plan_ts_init(root)
    }
}
