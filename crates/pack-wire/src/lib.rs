//! Cross-language backend-to-frontend wire contract parity pack.

pub mod rules_catalog;
pub mod scan_wire;

use std::path::Path;

use core_contract::config::load_repo_config;
use core_contract::types::{CodeAssumptions, Lang, RuleProbe, RuleSpec, StepResult};
use core_runner::pack::{
    DoctorCheck, GateContext, InitAction, LanguagePack, PackScan, ScanContext,
};
use core_scanner::workspace_roots::WorkspaceSnapshot;

/// Cross-language wire contract pack.
#[derive(Debug, Clone, Copy, Default)]
pub struct WirePack;

impl LanguagePack for WirePack {
    fn lang(&self) -> Lang {
        Lang::CrossWire
    }

    fn rules(&self) -> &'static [RuleSpec] {
        rules_catalog::WIRE_RULES
    }

    fn rule_probes(&self) -> &'static [RuleProbe] {
        rules_catalog::WIRE_PROBES
    }

    fn detect(&self, root: &Path) -> bool {
        if let Ok(cfg) = load_repo_config(root)
            && (!cfg.wire_dto_types.is_empty() || !cfg.wire_client_dirs.is_empty())
        {
            return true;
        }
        let has_backend = root.join("Cargo.toml").is_file() || root.join("go.mod").is_file();
        let has_frontend =
            root.join("package.json").is_file() || root.join("tsconfig.json").is_file();
        has_backend && has_frontend
    }

    fn detect_in_snapshot(&self, root: &Path, snapshot: &WorkspaceSnapshot) -> bool {
        if let Ok(cfg) = load_repo_config(root)
            && (!cfg.wire_dto_types.is_empty() || !cfg.wire_client_dirs.is_empty())
        {
            return true;
        }
        let has_backend = !snapshot.roots().rust_roots().is_empty()
            || !snapshot.roots().go_roots().is_empty()
            || snapshot
                .files()
                .iter()
                .any(|f| !f.is_manifest && matches!(f.lang, Lang::Rust | Lang::Go));
        let has_frontend = !snapshot.roots().ts_roots().is_empty()
            || snapshot
                .files()
                .iter()
                .any(|f| !f.is_manifest && f.lang == Lang::TypeScript);
        has_backend && has_frontend
    }

    fn scan_static(&self, ctx: &ScanContext<'_>) -> PackScan {
        PackScan {
            findings: scan_wire::scan_wire_contracts(ctx.files, ctx.config),
            assumptions: CodeAssumptions::default(),
        }
    }

    fn run_build_steps(&self, _ctx: &GateContext<'_>) -> Vec<StepResult> {
        Vec::new()
    }

    fn doctor_probes(&self, _root: &Path) -> Vec<DoctorCheck> {
        Vec::new()
    }

    fn init_actions(&self, _root: &Path) -> Vec<InitAction> {
        Vec::new()
    }
}
