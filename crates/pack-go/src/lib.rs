//! Go verification pack: 9 fast D0 static rules, `.go-arch-lint.yml` v3 boundary enforcement, and D1 Go toolchain gate.

pub mod arch_boundary;
pub(crate) mod ast;
pub mod build_gate;
pub mod doctor_init;
pub mod rules_catalog;
pub mod scan_source;
pub mod strip;

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use core_contract::hash::fnv1a_64_hex;
use core_contract::types::{CodeAssumptions, FileScope, Lang, RuleProbe, RuleSpec, StepResult};
use core_io::probe_tool;
use core_runner::pack::{
    DoctorCheck, GateContext, InitAction, LanguagePack, PackScan, ScanContext,
};

/// Go verification pack.
#[derive(Debug, Clone, Copy, Default)]
pub struct GoPack;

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
        root.join("go.mod").is_file() || root.join("go.work").is_file()
    }

    fn scan_static(&self, ctx: &ScanContext<'_>) -> PackScan {
        let mut findings = scan_source::scan_go_sources(ctx.files);
        findings.extend(arch_boundary::check_go_arch_boundaries(ctx.root, ctx.files));

        let mut assumptions = CodeAssumptions::default();
        for file in ctx.files {
            if file.lang != Lang::Go || file.is_manifest || file.scope != FileScope::Production {
                continue;
            }
            if let Some(raw) = core_scanner::walker::read_file_text(file) {
                assumptions.allow_attributes += raw
                    .lines()
                    .filter(|l| l.contains("//nolint") || l.contains("// nolint"))
                    .count();
            }
        }
        PackScan {
            findings,
            assumptions,
        }
    }

    fn collect_provenance(
        &self,
        root: &Path,
    ) -> (BTreeMap<String, String>, BTreeMap<String, String>) {
        let mut tools = BTreeMap::new();
        if let Some(go_ver) = probe_tool("go", "version", root) {
            tools.insert("go".to_string(), go_ver);
        }
        let mut locks = BTreeMap::new();
        if let Ok(bytes) = fs::read(root.join("go.sum")) {
            locks.insert("go.sum".to_string(), fnv1a_64_hex(&bytes));
        }
        (tools, locks)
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
