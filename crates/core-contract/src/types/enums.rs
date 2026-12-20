//! Core enum contracts shared across all `deslop` layers.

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

/// Whether the opt-in agent `Stop-Gate` hook runs automatically for this repository.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum StopGateMode {
    /// `deslop hook stop-gate` returns `{}` immediately unless `--force` is passed.
    #[default]
    Disabled,
    /// `deslop hook stop-gate` audits changes before an agent ends its turn.
    Enabled,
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
