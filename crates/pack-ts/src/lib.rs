//! TypeScript verification pack: 9 fast D0 static rules, D1 tooling gate, doctor, and init.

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

/// TypeScript verification pack.
#[derive(Debug, Clone, Copy, Default)]
pub struct TypeScriptPack;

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
        root.join("package.json").is_file() || root.join("tsconfig.json").is_file()
    }

    fn scan_static(&self, ctx: &ScanContext<'_>) -> PackScan {
        let findings = scan_source::scan_ts_sources(ctx.files);
        let mut assumptions = CodeAssumptions::default();
        for file in ctx.files {
            if file.lang != Lang::TypeScript
                || file.is_manifest
                || file.scope != FileScope::Production
            {
                continue;
            }
            if let Some(raw) = core_scanner::walker::read_file_text(file) {
                assumptions.allow_attributes += raw
                    .lines()
                    .filter(|l| {
                        l.contains("@ts-ignore")
                            || l.contains("@ts-expect-error")
                            || l.contains("@ts-nocheck")
                            || l.contains("eslint-disable")
                    })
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
        if let Some(bun) = probe_tool("bun", "--version", root) {
            tools.insert("bun".to_string(), bun);
        }
        if let Some(node) = probe_tool("node", "--version", root) {
            tools.insert("node".to_string(), node);
        }
        let mut locks = BTreeMap::new();
        for lock_name in ["bun.lock", "package-lock.json", "pnpm-lock.yaml"] {
            if let Ok(bytes) = fs::read(root.join(lock_name)) {
                locks.insert(lock_name.to_string(), fnv1a_64_hex(&bytes));
            }
        }
        (tools, locks)
    }

    fn run_build_steps(&self, ctx: &GateContext<'_>) -> Vec<StepResult> {
        build_gate::run_ts_build_steps(ctx)
    }

    fn doctor_probes(&self, root: &Path) -> Vec<DoctorCheck> {
        doctor_init::probe_ts_environment(root)
    }

    fn init_actions(&self, root: &Path) -> Vec<InitAction> {
        doctor_init::plan_ts_init(root)
    }
}
