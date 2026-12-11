//! Trait interface implemented by every `pack-*` language or cross-wire pack.

use std::collections::BTreeMap;
use std::path::Path;

use core_contract::types::{
    CodeAssumptions, Finding, Lang, Phase, RepoConfig, RuleProbe, RuleSpec, Status, StepResult,
};
use core_scanner::walker::ScannedFile;
use serde_json::{Value, json};

/// Context passed into static D0 scanning hooks.
#[derive(Debug, Clone)]
pub struct ScanContext<'a> {
    /// Repository root directory.
    pub root: &'a Path,
    /// Discovered files (already filtered when `--changed` is used).
    pub files: &'a [ScannedFile],
    /// Loaded `deslop.toml` settings.
    pub config: &'a RepoConfig,
}

/// Single-pass D0 output of one pack: findings plus production escape-hatch counts gathered from the same scan.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PackScan {
    /// Static findings emitted by the pack's D0 rules.
    pub findings: Vec<Finding>,
    /// `#[allow]`, `unsafe`, FFI, and inline-asm counts from production code.
    pub assumptions: CodeAssumptions,
}

/// Execution mode for `deslop gate --fail-fast`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailFastMode {
    /// Run all non-skipped steps to collect a complete picture.
    RunAll,
    /// Stop executing build steps after the first failing step.
    StopOnFailure,
}

/// Context passed into build/D1 (and target-triggered D2) gate steps.
#[derive(Debug, Clone)]
pub struct GateContext<'a> {
    /// Repository root directory.
    pub root: &'a Path,
    /// Active gate lifecycle phase (D1 steps run on `PostBuild`/`PrePr`; D2 formal checks run on `PrePr`).
    pub phase: Phase,
    /// Step names skipped explicitly by the user.
    pub skip_steps: &'a [String],
    /// Whether to abort remaining steps after a failure.
    pub fail_fast: FailFastMode,
    /// Loaded `deslop.toml` settings.
    pub config: &'a RepoConfig,
}

/// Severity classification of a `deslop doctor` diagnostic probe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProbeLevel {
    /// Everything required for this tool or setting is healthy.
    Healthy,
    /// Optional tool is missing or outdated (causes degraded gates, not broken builds).
    Degraded,
    /// Required tool missing or environment conflict (must fix before building).
    Blocking,
}

/// Single diagnostic check item reported by `deslop doctor`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DoctorCheck {
    /// Short identifier (e.g. `rustc`, `clippy`, `rustc_wrapper`).
    pub name: String,
    /// Health level.
    pub level: ProbeLevel,
    /// Observed version or diagnostic status.
    pub observation: String,
    /// Exact action the user should take if not `Healthy`.
    pub action: String,
}

/// Planned or applied filesystem change from `deslop init`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InitAction {
    /// Relative path inside the target repository.
    pub rel_path: String,
    /// What this file enforces.
    pub purpose: String,
    /// Planned disposition (`create`, `keep`, `update`).
    pub disposition: String,
    /// Desired file contents (if `create` or `update`).
    pub content: String,
    /// Whether executable permission bit (`0o755`) should be set on Unix.
    pub executable: InitExecutable,
}

/// File permission mode for generated hook scripts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InitExecutable {
    /// Regular non-executable config file (`0o644`).
    Regular,
    /// Executable hook script (`0o755`).
    Script,
}

/// Unified interface implemented by `pack-rust`, `pack-go`, `pack-ts`, and `pack-wire`.
pub trait LanguagePack: Send + Sync {
    /// Language family owned by this pack.
    fn lang(&self) -> Lang;

    /// Canonical rule specifications with self-explanatory summaries, reasons, and fixes.
    fn rules(&self) -> &'static [RuleSpec];

    /// Planted broken/clean probes covering every rule in `rules()`; drives able_to_fail tests and `deslop selftest`.
    fn rule_probes(&self) -> &'static [RuleProbe];

    /// Returns true if `root` contains projects belonging to this pack.
    fn detect(&self, root: &Path) -> bool;

    /// Runs fast deterministic D0 static checks in one pass, returning findings and production escape-hatch counts together.
    fn scan_static(&self, ctx: &ScanContext<'_>) -> PackScan;

    /// Discovers lockfile hashes and compiler toolchain versions for receipt attribution.
    fn collect_provenance(
        &self,
        _root: &Path,
    ) -> (BTreeMap<String, String>, BTreeMap<String, String>) {
        (BTreeMap::new(), BTreeMap::new())
    }

    /// Executes D1 compiler, linter, test, and dependency steps.
    fn run_build_steps(&self, ctx: &GateContext<'_>) -> Vec<StepResult>;

    /// Probes installed tools and config conflicts for `deslop doctor`.
    fn doctor_probes(&self, root: &Path) -> Vec<DoctorCheck>;

    /// Proposes or writes starter configs and git hooks for `deslop init`.
    fn init_actions(&self, root: &Path) -> Vec<InitAction>;
}

/// Helper converting exit code / timeout output into a uniform `StepResult`.
#[must_use]
pub fn missing_tool_step(name: &str, install_hint: &str) -> StepResult {
    StepResult {
        name: name.to_string(),
        layer: core_contract::types::Layer::BuildD1,
        status: Status::Degraded,
        duration_ms: 0,
        summary: format!("Optional tool unavailable; step marked degraded ({install_hint})."),
        details: vec![format!("Install: {install_hint}")],
        test_counts: None,
    }
}

/// Renders `deslop doctor` diagnostic probes into human-readable terminal text.
#[must_use]
pub fn render_doctor_human(checks: &[DoctorCheck]) -> String {
    let mut out = String::from("=== Environment Doctor ===\n");
    for c in checks {
        let tag = match c.level {
            ProbeLevel::Healthy => "OK      ",
            ProbeLevel::Degraded => "OPTIONAL",
            ProbeLevel::Blocking => "BLOCKING",
        };
        out.push_str(&format!("  [{tag}] {:<16} {}\n", c.name, c.observation));
        if !c.action.is_empty() {
            out.push_str(&format!("             Action: {}\n", c.action));
        }
    }
    out
}

/// Serializes `deslop doctor` diagnostic probes into a typed JSON object.
#[must_use]
pub fn doctor_checks_to_json(checks: &[DoctorCheck]) -> Value {
    let has_blocking = checks.iter().any(|c| c.level == ProbeLevel::Blocking);
    let items: Vec<Value> = checks
        .iter()
        .map(|c| {
            let lvl = match c.level {
                ProbeLevel::Healthy => "healthy",
                ProbeLevel::Degraded => "degraded",
                ProbeLevel::Blocking => "blocking",
            };
            json!({
                "name": c.name,
                "level": lvl,
                "observation": c.observation,
                "action": c.action,
            })
        })
        .collect();
    json!({
        "blocking": has_blocking,
        "checks": items,
    })
}
