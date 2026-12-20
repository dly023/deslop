//! Go verification pack: 13 fast D0 static rules, `.go-arch-lint.yml` v3 boundary enforcement (root & nested monorepo modules), and D1 Go toolchain gate.

pub mod arch_boundary;
pub(crate) mod ast;
pub mod build_gate;
pub mod doctor_init;
pub(crate) mod dup_helper;
pub mod rules_catalog;
pub mod scan_source;
pub mod strip;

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

/// Go verification pack.
#[derive(Debug, Clone, Copy, Default)]
pub struct GoPack;

fn go_provenance_from_roots(
    root: &Path,
    go_roots: &[String],
) -> (BTreeMap<String, String>, BTreeMap<String, String>) {
    let mut tools = BTreeMap::new();
    if let Some(go_ver) = probe_tool("go", "version", root) {
        tools.insert("go".to_string(), go_ver);
    }
    let mut locks = BTreeMap::new();
    for sub in go_roots {
        let sum_path = if sub.is_empty() {
            root.join("go.sum")
        } else {
            root.join(sub).join("go.sum")
        };
        if let Ok(bytes) = fs::read(sum_path) {
            let key = if sub.is_empty() {
                "go.sum".to_string()
            } else {
                format!("{sub}/go.sum")
            };
            locks.insert(key, fnv1a_64_hex(&bytes));
        }
    }
    (tools, locks)
}

impl LanguagePack for GoPack {
    fn lang(&self) -> Lang {
        Lang::Go
    }

    fn rules(&self) -> &'static [RuleSpec] {
        rules_catalog::GO_RULES
    }

    fn rule_probes(&self) -> &'static [RuleProbe] {
        rules_catalog::GO_PROBES
    }

    fn detect(&self, root: &Path) -> bool {
        root.join("go.mod").is_file()
            || root.join("go.work").is_file()
            || !WorkspaceRoots::discover_on_disk(root).go_roots().is_empty()
    }

    fn detect_in_snapshot(&self, root: &Path, snapshot: &WorkspaceSnapshot) -> bool {
        root.join("go.mod").is_file()
            || root.join("go.work").is_file()
            || !snapshot.roots().go_roots().is_empty()
    }

    fn scan_static(&self, ctx: &ScanContext<'_>) -> PackScan {
        let mut scan = scan_source::scan_go_sources(ctx.files, ctx.config);
        scan.findings
            .extend(arch_boundary::check_go_arch_boundaries(ctx.root, ctx.files));
        scan.findings.extend(dup_helper::scan_duplicate_go_helpers(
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
        go_provenance_from_roots(root, roots.go_roots())
    }

    fn collect_provenance_in_snapshot(
        &self,
        root: &Path,
        snapshot: &WorkspaceSnapshot,
    ) -> (BTreeMap<String, String>, BTreeMap<String, String>) {
        go_provenance_from_roots(root, snapshot.roots().go_roots())
    }

    fn run_build_steps(&self, ctx: &GateContext<'_>) -> Vec<StepResult> {
        build_gate::run_go_build_steps(ctx)
    }

    fn doctor_probes(&self, root: &Path) -> Vec<DoctorCheck> {
        doctor_init::probe_go_environment(root)
    }

    fn init_actions(&self, root: &Path) -> Vec<InitAction> {
        doctor_init::plan_go_init(root)
    }
}
