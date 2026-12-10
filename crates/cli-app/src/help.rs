//! Self-explanatory `--help` documentation for `deslop` and every subcommand.

/// Prints root or subcommand help text cleanly explaining purpose, lifecycle phase, flags, and examples.
#[must_use]
pub fn help_text(topic: Option<&str>) -> &'static str {
    match topic {
        Some("doctor") => HELP_DOCTOR,
        Some("init") => HELP_INIT,
        Some("check") => HELP_CHECK,
        Some("gate") => HELP_GATE,
        Some("inspect") => HELP_INSPECT,
        Some("waive") => HELP_WAIVE,
        Some("deps") => HELP_DEPS,
        Some("timings") => HELP_TIMINGS,
        Some("ai") => HELP_AI,
        Some("mcp") => HELP_MCP,
        _ => HELP_ROOT,
    }
}

/// Complete list of `(command_topic, help_text)` pages inspected by `deslop ai review-copy`.
#[must_use]
pub const fn all_help_pages() -> &'static [(&'static str, &'static str)] {
    &[
        ("root", HELP_ROOT),
        ("doctor", HELP_DOCTOR),
        ("init", HELP_INIT),
        ("check", HELP_CHECK),
        ("gate", HELP_GATE),
        ("inspect", HELP_INSPECT),
        ("waive", HELP_WAIVE),
        ("deps", HELP_DEPS),
        ("timings", HELP_TIMINGS),
        ("ai", HELP_AI),
        ("mcp", HELP_MCP),
    ]
}

const HELP_ROOT: &str = "\
deslop — layered code-slop, security, and verification-honesty harness

WHAT IT DOES
  Catches AI-generated shortcuts, missing error handling, concurrency hazards,
  and fake verification passes before they land in git history.

LIFECYCLE COMMANDS (in workflow order)
  doctor    [init]       Check installed tools and detect conflicting RUSTC_WRAPPER settings
  init      [init]       Preview or write starter clippy.toml, deny.toml, deslop.toml, and hooks
  check     [pre-commit] Run sub-second static checks without compiling or invoking AI
  gate      [post-build] Run static checks + formatter, Clippy, tests, deps, and architecture lints,
                         and record an honest verification receipt (marked tainted if anything was skipped)
  inspect   [pre-pr]     Read a receipt or diff base vs. head receipts to block silent regressions
  waive     [exception]  Record a justified, optionally expiring rule exception in .deslop/waivers.json
  deps      [build]      Inspect Cargo.lock for duplicate crate versions and native OpenSSL deps
  timings   [build]      Analyze `cargo build --timings` HTML and highlight slow duplicate crates
  ai        [harness]    Generate/check multi-agent plugin files or print copy-review packet
  mcp       [agent]      Run the stdio JSON-RPC 2.0 MCP server for coding agents

EXAMPLES
  deslop doctor
  deslop check --changed --strict
  deslop gate --phase post-build --receipt .deslop/receipt.json
  deslop inspect --diff base-receipt.json .deslop/receipt.json
  deslop ai sync --check

Run `deslop <command> --help` for detailed flags and examples for any command.
";

const HELP_DOCTOR: &str = "\
deslop doctor — diagnose local toolchains and build cache conflicts (phase: init)

FLAGS
  --cwd <dir>   Target repository directory (default: current directory)
  --json        Emit machine-readable JSON instead of human text

WHAT IT CHECKS
  Probes Rust (rustc, cargo, rustfmt, clippy, cargo-deny, cargo-machete, deslop-please),
  Go (go, golangci-lint, go-arch-lint, govulncheck), and TypeScript (bun, node, tsc,
  oxlint, biome, knip) plus conflicting RUSTC_WRAPPER settings.
";

const HELP_INIT: &str = "\
deslop init — preview or install starter guardrails and agent hooks (phase: init)

FLAGS
  --apply       Write missing config files and hook scripts atomically (default: dry-run preview)
  --dry-run     Preview planned changes without modifying disk (default)
  --cwd <dir>   Target repository directory (default: current directory)
  --json        Emit JSON action plan
";

const HELP_CHECK: &str = "\
deslop check — run sub-second static checks without compiling (phase: pre-commit)

FLAGS
  --changed     Scan only files changed/untracked in git (plus manifests)
  --strict      Treat warnings (not only errors) as a failing exit code (2)
  --lang <l>    Filter to a specific pack: rust, go, typescript (ts), or wire
  --format <f>  Output format: human (default), json, sarif, or github
  --json        Shorthand for `--format json`
  --sarif       Shorthand for `--format sarif`
  --github      Shorthand for `--format github`
  --cwd <dir>   Target repository directory (default: current directory)

EXIT CODES
  0  Zero blocking errors (and zero warnings under --strict)
  1  Invalid flags or unreadable repository config
  2  One or more static findings failed
";

const HELP_GATE: &str = "\
deslop gate — run full static + compiler verification and emit a trust receipt (phase: post-build)

FLAGS
  --phase <p>        Verification phase: pre-commit (D0 only) or post-build (D0 + D1, default)
  --strict           Fail (exit 2) on warnings or degraded steps when optional tools are missing
  --fail-fast        Stop running later build steps after the first failing step
  --skip <csv>       Comma-separated step names to skip (always marks the receipt TAINTED)
  --receipt [path]   Write receipt JSON atomically (defaults to .deslop/receipt.json when flag is given)
  --lang <l>         Filter language pack (default: auto-detect)
  --cwd <dir>        Target repository directory (default: current directory)
  --json             Emit structured JSON output
";

const HELP_INSPECT: &str = "\
deslop inspect — verify whether a gate receipt is clean or detect PR regressions (phase: pre-pr)

USAGE
  deslop inspect [path] [--json]
  deslop inspect --diff <base-receipt.json> <head-receipt.json> [--json]

WHAT `--diff` BLOCKS (EXIT 2)
  Fails whenever head introduces any failed step, switches from untainted to tainted,
  or increases waivers, expired waivers, #[allow] suppressions, unsafe/FFI/asm, or static errors.
";

const HELP_WAIVE: &str = "\
deslop waive — record an explicit rule exception with a required technical justification

USAGE
  deslop waive <RULE_ID> --reason \"<why this exception is safe (>= 12 chars)>\" [options]

OPTIONS
  --file <relpath>       Limit waiver to a single workspace-relative file
  --expires <YYYY-MM-DD> Automatically fail with CORE_EXPIRED_WAIVER after this date
  --cwd <dir>            Target repository directory (default: current directory)
  --json                 Emit JSON record

NOTE
  Placeholder reasons like \"fix\", \"todo\", or \"needed\" are rejected. Any active waiver
  marks future receipts TAINTED until the underlying code is fixed cleanly.
";

const HELP_DEPS: &str = "\
deslop deps — inspect Cargo.lock for duplicate crate versions and native OpenSSL dependencies

FLAGS
  --cwd <dir>   Target repository directory (default: current directory)
  --json        Emit JSON report
";

const HELP_TIMINGS: &str = "\
deslop timings — rank slowest crates from `cargo build --timings` and flag duplicate versions

FLAGS
  --file <path>  Explicit path to cargo-timing*.html (auto-discovers from CARGO_TARGET_DIR otherwise)
  --cwd <dir>    Target repository directory (default: current directory)
  --json         Emit JSON report
";

const HELP_AI: &str = "\
deslop ai — sync multi-agent harness plugins and prepare blinded copy-clarity reviews

USAGE
  deslop ai sync [--check] [--out <dir>] [--json]
  deslop ai review-copy [--json]

SUBCOMMANDS
  sync         Generate (or verify with --check) plugin manifests, skills, Codex openai.yaml policies,
               and agent files for Antigravity, Claude Code, Codex, and Cursor
  review-copy  Print all CLI help, rules, principles, and skills as one packet for blind third-party review
";

const HELP_MCP: &str = "\
deslop mcp — start the zero-dependency stdio JSON-RPC 2.0 MCP server

WHAT IT EXPOSES
  Exposes deslop_doctor, deslop_check, deslop_gate, deslop_inspect, deslop_waive,
  deslop_deps, deslop_ai_sync, and deslop_review_copy over newline-delimited stdio JSON-RPC.
";
