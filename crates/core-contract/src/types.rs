//! Typed contracts shared across all `deslop` layers.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Lifecycle phase in which a check or gate runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Phase {
    /// Repository setup and environment diagnostics.
    Init,
    /// Sub-second pure static checks on every edit or commit.
    PreCommit,
    /// Compiler, lint, test, dependency, and architecture checks after building.
    PostBuild,
    /// Receipt regression diff and cognitive review before merging.
    PrePr,
}

impl Phase {
    /// Parses a lifecycle phase from CLI text.
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "init" | "doctor" => Some(Self::Init),
            "pre-commit" | "precommit" => Some(Self::PreCommit),
            "post-build" | "postbuild" => Some(Self::PostBuild),
            "pre-pr" | "prepr" => Some(Self::PrePr),
            _ => None,
        }
    }
}

/// Verification mechanism tier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Layer {
    /// Pure static deterministic pattern and structure checks (< 500ms, zero AI).
    StaticD0,
    /// Deterministic compiler, linter, and package checks.
    BuildD1,
    /// Runtime, concurrency, or formal verification checks.
    RuntimeD2,
    /// AI cognitive review and copy clarity checks.
    AiAuditA1,
}

impl Layer {
    /// Stable string identifier for receipts and JSON reports.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::StaticD0 => "D0-static",
            Self::BuildD1 => "D1-build",
            Self::RuntimeD2 => "D2-runtime",
            Self::AiAuditA1 => "A1-ai",
        }
    }
}

/// Target language or cross-boundary pack.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Lang {
    /// Language-agnostic repository rules.
    Agnostic,
    /// Rust source, Cargo manifest, and workspace checks.
    Rust,
    /// Go source, module, and architecture boundary checks.
    Go,
    /// TypeScript / frontend checks.
    TypeScript,
    /// Cross-language backend-to-frontend wire contract checks.
    CrossWire,
}

impl Lang {
    /// Stable lowercase name for configs and CLI filters.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Agnostic => "agnostic",
            Self::Rust => "rust",
            Self::Go => "go",
            Self::TypeScript => "typescript",
            Self::CrossWire => "cross-wire",
        }
    }

    /// Parses a language identifier from config or CLI input.
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "agnostic" | "core" => Some(Self::Agnostic),
            "rust" | "rs" => Some(Self::Rust),
            "go" | "golang" => Some(Self::Go),
            "ts" | "typescript" => Some(Self::TypeScript),
            "wire" | "cross-wire" => Some(Self::CrossWire),
            _ => None,
        }
    }
}

/// Severity of an audit finding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    /// Blocks passing the check or gate immediately.
    Error,
    /// Signals technical debt or hazard; fails when `--strict` is enabled.
    Warning,
}

impl Severity {
    /// Stable lowercase label.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warning => "warning",
        }
    }
}

/// Classification of a scanned file's role in the project.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum FileScope {
    /// Shipping library or binary source code.
    Production,
    /// Build script such as `build.rs`.
    BuildScript,
    /// Unit or integration test files.
    Test,
    /// Benchmark targets.
    Bench,
    /// Example targets.
    Example,
}

impl FileScope {
    /// Returns true for code that runs in production binaries/libraries or build scripts.
    #[must_use]
    pub const fn is_production_code(self) -> bool {
        matches!(self, Self::Production | Self::BuildScript)
    }
}

/// Execution outcome of a single step or overall verification gate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    /// All checks completed cleanly with zero blocking issues.
    Pass,
    /// At least one check failed or timed out.
    Fail,
    /// Core checks passed, but one or more optional external tools were missing.
    Degraded,
}

impl Status {
    /// Stable lowercase identifier.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pass => "pass",
            Self::Fail => "fail",
            Self::Degraded => "degraded",
        }
    }
}

/// Supported CLI output encodings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputFormat {
    /// Self-explanatory grouped terminal report.
    Human,
    /// Structured JSON for automation and scripts.
    Json,
    /// SARIF 2.1.0 for code-scanning integrations.
    Sarif,
    /// GitHub Actions workflow annotations (`::error` / `::warning`).
    Github,
}

/// Strictness mode for warnings and degraded optional tools.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StrictMode {
    /// Warnings report debt; missing optional tools yield `degraded`.
    Standard,
    /// Warnings and missing optional tools fail with exit code 2.
    Strict,
}

/// Static specification of a registered rule with mandatory self-explanatory copy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RuleSpec {
    /// Globally unique uppercase rule code, e.g. `RUST_PROD_UNWRAP`.
    pub id: &'static str,
    /// Target language pack owning this rule.
    pub lang: Lang,
    /// Verification layer.
    pub layer: Layer,
    /// Default finding severity.
    pub default_severity: Severity,
    /// Plain-language description of what this rule detects.
    pub summary: &'static str,
    /// Plain-language explanation of the real harm or bug this causes.
    pub why: &'static str,
    /// Concrete, actionable fix instruction.
    pub fix: &'static str,
}

/// Planted broken + clean fixture pair proving one rule fires on bad code and stays silent on clean code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RuleProbe {
    /// Rule ID that must fire on `bad_files` and stay silent on `good_files`.
    pub rule_id: &'static str,
    /// Repo-relative `(path, contents)` files written for the broken variant (include manifests/config such as `deslop.toml` when needed).
    pub bad_files: &'static [(&'static str, &'static str)],
    /// Repo-relative `(path, contents)` files written for the clean variant.
    pub good_files: &'static [(&'static str, &'static str)],
}

/// Concrete issue emitted during static or structural inspection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    /// Rule identifier from `RuleSpec`.
    pub rule_id: String,
    /// Language pack that emitted the finding.
    pub lang: Lang,
    /// Verification layer.
    pub layer: Layer,
    /// Effective severity.
    pub severity: Severity,
    /// Workspace-relative POSIX path, or `.` for workspace-level issues.
    pub file: String,
    /// 1-based line number (`1` for file-level checks).
    pub line: usize,
    /// Plain-language statement of what failed on this line/file.
    pub what: String,
    /// Plain-language statement of why it matters.
    pub why: String,
    /// Concrete fix instruction.
    pub fix: String,
    /// Sanitized single-line source excerpt.
    pub snippet: String,
}

/// Recorded project-level waiver stored in `.deslop/waivers.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Waiver {
    /// Exact rule identifier being waived.
    pub rule: String,
    /// Substantive technical justification.
    pub reason: String,
    /// Optional workspace-relative file path limiting waiver scope.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// UTC ISO-8601 timestamp when recorded.
    pub added_at: String,
    /// Optional `YYYY-MM-DD` expiration date.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_on: Option<String>,
}

/// Aggregate test counts captured during a build gate test step.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TestCounts {
    /// Total tests executed and passed across unit, integration, and doc suites.
    pub passed: usize,
    /// Total tests marked `#[ignore]` or skipped.
    pub ignored: usize,
}

/// Whether default Cargo features remain enabled when selecting explicit features.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DefaultFeaturesMode {
    /// Keep Cargo default features enabled alongside explicit features.
    IncludeDefault,
    /// Pass `--no-default-features` to Cargo commands.
    DisableDefault,
}

/// Mutually exclusive Cargo feature selection configured in `deslop.toml`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum RustFeatureSelection {
    /// Use the manifest's default features.
    #[default]
    Default,
    /// Enable every feature (`--all-features`).
    AllFeatures,
    /// Enable an explicit feature list with or without default features.
    Selected {
        /// Whether Cargo default features stay enabled.
        default_features: DefaultFeaturesMode,
        /// Explicit feature names passed via `--features`.
        features: Vec<String>,
    },
}

/// Result of a single verification step inside `deslop gate`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepResult {
    /// Step name (e.g. `static_audit`, `rust_fmt`, `rust_clippy`).
    pub name: String,
    /// Verification layer.
    pub layer: Layer,
    /// Pass, Fail, or Degraded.
    pub status: Status,
    /// Execution duration in milliseconds.
    pub duration_ms: u64,
    /// Self-explanatory summary for operators.
    pub summary: String,
    /// Optional truncated details or remediation commands.
    pub details: Vec<String>,
    /// Optional executed/ignored test counts parsed from test runner output.
    pub test_counts: Option<TestCounts>,
}

/// Aggregate counters from `deslop check`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AuditSummary {
    /// Total source and manifest files inspected.
    pub files_scanned: usize,
    /// Active error count after waivers.
    pub errors: usize,
    /// Active warning count after waivers.
    pub warnings: usize,
    /// Findings suppressed by valid inline or project waivers.
    pub waived_count: usize,
    /// Project waivers that matched zero active findings or missing files.
    pub stale_waivers: usize,
    /// Health score from 0 to 100.
    pub score: u32,
    /// Wall-clock scan duration in milliseconds.
    pub duration_ms: u64,
}

/// Codebase assumptions recorded into a verification receipt so reviewers spot hidden escape hatches.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CodeAssumptions {
    /// Active waivers suppressing findings.
    pub waived_count: usize,
    /// Project waivers whose `expires_on` date has passed.
    pub expired_waivers: usize,
    /// `#[allow(...)]` or lint disable annotations found in production code.
    pub allow_attributes: usize,
    /// `unsafe` blocks or items in production code.
    pub unsafe_blocks: usize,
    /// `extern "..."` FFI boundaries in production code.
    pub ffi_externs: usize,
    /// Inline assembly invocations in production code.
    pub inline_asm: usize,
    /// Human-readable descriptions of active project waivers.
    pub project_waivers: Vec<String>,
}

fn default_schema_version() -> u32 {
    1
}

/// Tamper-evident record of a `deslop gate` run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerificationReceipt {
    /// Receipt format version (`1`).
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    /// UTC ISO-8601 timestamp when generated.
    pub generated_at: String,
    /// Git commit SHA at `HEAD`, if inside a git repository.
    #[serde(default)]
    pub git_head: Option<String>,
    /// True if tracked or untracked changes existed when the gate ran.
    #[serde(default)]
    pub git_dirty: bool,
    /// Versions of compilers/tools invoked.
    #[serde(default)]
    pub toolchain_versions: BTreeMap<String, String>,
    /// FNV-1a-64 hashes of lockfiles (`Cargo.lock`, `go.sum`, etc.).
    #[serde(default)]
    pub lockfile_hashes: BTreeMap<String, String>,
    /// Overall gate status.
    pub status: Status,
    /// True if verification was weakened (skipped steps, missing tools, waivers, dirty tree, unverified unsafe).
    pub tainted: bool,
    /// Plain-language reasons explaining why `tainted` is true.
    #[serde(default)]
    pub taint_reasons: Vec<String>,
    /// Steps that passed cleanly.
    #[serde(default)]
    pub verified_steps: Vec<String>,
    /// Steps that failed.
    #[serde(default)]
    pub failed_steps: Vec<String>,
    /// Steps degraded due to missing optional external tools.
    #[serde(default)]
    pub degraded_steps: Vec<String>,
    /// Steps explicitly skipped via `--skip`.
    #[serde(default)]
    pub skipped_steps: Vec<String>,
    /// Recorded waivers and safety escape hatches.
    pub assumptions: CodeAssumptions,
    /// Static audit metrics from the run.
    pub audit: AuditSummary,
    /// Aggregated executed and ignored test counts from test steps.
    #[serde(default)]
    pub tests: TestCounts,
}

/// Repository-level `deslop.toml` settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoConfig {
    /// Explicitly enabled language packs (empty means auto-detect).
    pub languages: Vec<Lang>,
    /// Maximum allowed lines for production source files.
    pub max_prod_file_lines: usize,
    /// Expected strictly lower-triangular crate prefix order (e.g. `["core", "pack", "ai", "mcp", "cli"]`).
    pub layer_order: Vec<String>,
    /// Optional explicit crate order enforcing a strictly lower-triangular DSM within and across layers.
    pub crate_order: Vec<String>,
    /// Relative directory names skipped during scanning.
    pub exclude_dirs: Vec<String>,
    /// Explicitly disabled rule IDs.
    pub disabled_rules: Vec<String>,
    /// Protocol struct names requiring exhaustive destructuring in wire checks.
    pub wire_dto_types: Vec<String>,
    /// Relative directories permitted to issue raw backend transport calls.
    pub wire_client_dirs: Vec<String>,
    /// Mutually exclusive Cargo feature selection passed to `cargo clippy` / `test` / `doc`.
    pub rust_feature_selection: RustFeatureSelection,
}

impl Default for RepoConfig {
    fn default() -> Self {
        Self {
            languages: Vec::new(),
            max_prod_file_lines: 800,
            layer_order: Vec::new(),
            crate_order: Vec::new(),
            exclude_dirs: Vec::new(),
            disabled_rules: Vec::new(),
            wire_dto_types: Vec::new(),
            wire_client_dirs: Vec::new(),
            rust_feature_selection: RustFeatureSelection::Default,
        }
    }
}
