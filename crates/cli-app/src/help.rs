//! Self-explanatory `--help` documentation for `deslop` and every subcommand.

/// Prints root or subcommand help text cleanly explaining purpose, lifecycle phase, flags, and examples.
#[must_use]
pub(crate) fn help_text(topic: Option<&str>) -> &'static str {
    match topic {
        Some("doctor") => HELP_DOCTOR,
        Some("init") => HELP_INIT,
        Some("check") => HELP_CHECK,
        Some("gate") => HELP_GATE,
        Some("inspect") => HELP_INSPECT,
        Some("waive") => HELP_WAIVE,
        Some("deps") => HELP_DEPS,
        Some("dsm") => HELP_DSM,
        Some("timings") => HELP_TIMINGS,
        Some("selftest") => HELP_SELFTEST,
        Some("ai") => HELP_AI,
        Some("mcp") => HELP_MCP,
        Some("hook") => HELP_HOOK,
        _ => HELP_ROOT,
    }
}

/// Complete list of `(command_topic, help_text)` pages inspected by `deslop ai review-copy`.
#[must_use]
pub(crate) const fn all_help_pages() -> &'static [(&'static str, &'static str)] {
    &[
        ("root", HELP_ROOT),
        ("doctor", HELP_DOCTOR),
        ("init", HELP_INIT),
        ("check", HELP_CHECK),
        ("gate", HELP_GATE),
        ("inspect", HELP_INSPECT),
        ("waive", HELP_WAIVE),
        ("deps", HELP_DEPS),
        ("dsm", HELP_DSM),
        ("timings", HELP_TIMINGS),
        ("selftest", HELP_SELFTEST),
        ("ai", HELP_AI),
        ("mcp", HELP_MCP),
        ("hook", HELP_HOOK),
    ]
}

const HELP_ROOT: &str = "\
deslop — layered code-slop, security, and verification-honesty harness

WHAT IT DOES
  Catches AI-generated shortcuts, missing error handling, concurrency hazards,
  and fake verification passes before they land in git history.

LIFECYCLE COMMANDS (in workflow order)
  doctor    [init]       Check installed tools and conflicting RUSTC_WRAPPER compiler-cache settings
  init      [init]       Preview or write starter clippy.toml, deny.toml, deslop.toml, and hooks
  check     [pre-commit] Run sub-second static checks without compiling or invoking AI
  gate      [post-build] Run static checks + formatter, Clippy, tests, deps, and architecture lints,
                         and record an honest receipt (marked TAINTED/untrusted if anything was
                         skipped, degraded by missing tools, waived, or run on uncommitted edits)
  inspect   [pre-pr]     Read a receipt or diff base vs. head receipts to block silent regressions
  waive     [exception]  Record a justified, optionally expiring rule exception in .deslop/waivers.json
  deps      [build]      Inspect Cargo.lock for duplicate versions, git sources, native TLS, and workspace features
  dsm       [arch]       Render workspace Dependency Structure Matrix (DSM) and enforce lower-triangular `crate_order`
  timings   [build]      Analyze `cargo build --timings` HTML and highlight slow duplicate crates
  selftest  [verify]     Plant broken and clean fixtures to prove deslop rules and receipt diffs catch real defects
  ai        [harness]    Generate/check multi-agent plugin files, crate context, or copy-review packet
  mcp       [agent]      Run the stdio MCP server or print/install/check client registrations
  hook      [agent]      Run fast opt-in agent Stop-Gate hooks or print Claude/Codex hook snippets

EXAMPLES
  deslop doctor
  deslop check --changed --strict
  deslop gate --phase post-build --receipt .deslop/receipt.json
  deslop inspect --diff base-receipt.json .deslop/receipt.json
  deslop selftest
  deslop ai crate-context --write
  deslop mcp print --client all
  deslop ai sync --check

Run `deslop <command> --help` for detailed flags and examples for any command.
";

const HELP_DOCTOR: &str = "\
deslop doctor — diagnose local toolchains and build cache conflicts (phase: init)

FLAGS
  --cwd <dir>   Target repository directory (default: current directory '.')
  --json        Emit machine-readable JSON instead of human text

WHAT IT CHECKS
  Probes Rust (rustc, cargo, rustfmt, clippy, cargo-deny, cargo-machete, deslop-please,
  rust-analyzer, kache/sccache/worktree target conflicts, missing RUSTC_WRAPPER binaries),
  Go (go, golangci-lint, go-arch-lint, govulncheck), and TypeScript (bun, node, tsc,
  oxlint, biome, knip).

EXIT CODES
  0  No blocking issues found (optional linters may still be reported as OPTIONAL)
  1  Invalid flags or unreadable workspace directory
  2  One or more blocking toolchain or config issues detected
";

const HELP_INIT: &str = "\
deslop init — preview or install starter guardrails and agent hooks (phase: init)

FLAGS
  --apply       Write missing config files and hook scripts atomically (default: dry-run preview)
  --dry-run     Preview planned changes without modifying disk (default)
  --cwd <dir>   Target repository directory (default: current directory '.')
  --json        Emit JSON action plan
";

const HELP_CHECK: &str = "\
deslop check — run sub-second static checks without compiling (phase: pre-commit)

FLAGS
  --changed        Scan only files changed/untracked in git (plus manifests)
  --changed-lines  Report findings only on modified/added Git diff hunks (plus file-wide structural rules)
  --base <rev>     Compare against Git revision <rev> instead of HEAD (implies --changed-lines when no scope flag is set)
  --strict         Treat warnings (not only errors) as a failing exit code (2)
  --lang <l>    Filter to a specific pack: rust, go, typescript (ts), or wire
  --format <f>  Output format: human (default), json, sarif (SARIF 2.1.0 for code-scanning tools),
                or github (GitHub Actions annotations)
  --json        Shorthand for `--format json`
  --sarif       Shorthand for `--format sarif`
  --github      Shorthand for `--format github`
  --cwd <dir>   Target repository directory (default: current directory '.')

NOTE
  Audit Score (0-100 health index = 100 - 15*errors - 5*warnings) is informational; exit
  codes depend strictly on blocking error counts and `--strict`.

EXIT CODES
  0  Zero blocking errors (and zero warnings under --strict)
  1  Invalid flags or unreadable repository config
  2  One or more static findings failed
";

const HELP_GATE: &str = "\
deslop gate — run static + compiler verification and emit a trust receipt (phase: post-build)

FLAGS
  --phase <p>        Verification phase: pre-commit (fast static checks only),
                     post-build (static + compiler/linter/test checks, default),
                     or pre-pr (same as post-build)
  --strict           Fail (exit 2) on warnings or degraded steps when optional tools are missing
  --require-untainted
                     Fail (exit 2) if the resulting receipt is TAINTED (dirty tree, waivers, skips, unsafe)
  --fail-fast        Stop running later build steps after the first failing step
  --skip <csv>       Comma-separated step names to skip (for example `rust_deny,rust_machete`;
                     run `deslop gate` once to see exact step names). Always marks receipt TAINTED.
  --receipt [path]   Write receipt JSON atomically (defaults to .deslop/receipt.json when flag is given)
  --lang <l>         Filter language pack: rust, go, typescript (ts), or wire (default: auto-detect)
  --cwd <dir>        Target repository directory (default: current directory '.')
  --json             Emit structured JSON output

EXIT CODES
  0  All executed gate steps passed (plus zero warnings/degraded steps if `--strict` is set)
  1  Invalid flags, unsupported phase, or I/O error writing receipt
  2  One or more gate steps failed (or warnings/degraded under `--strict`, or receipt TAINTED under `--require-untainted`)
";

const HELP_INSPECT: &str = "\
deslop inspect — read a gate receipt or diff base vs. head receipts (phase: pre-pr)

USAGE
  deslop inspect [path] [--cwd <dir>] [--json]
  deslop inspect --diff <base-receipt.json> <head-receipt.json> [--cwd <dir>] [--json]

FLAGS
  [path]        Receipt JSON path to read (default: .deslop/receipt.json)
  --diff <b h>  Compare base receipt vs. head receipt and fail on any regression
  --cwd <dir>   Target repository directory (default: current directory '.')
  --json        Emit structured JSON output

WHAT `--diff` BLOCKS (EXIT 2)
  Fails whenever head has any failing gate step, turns from untainted to tainted, shrinks passing test
  counts or increases ignored/skipped tests, or increases waivers, expired waivers, #[allow] suppressions,
  unsafe/foreign-function (FFI)/inline assembly, skipped/degraded steps, or static audit errors/warnings.

EXIT CODES
  0  Single-receipt mode: receipt is readable (read-only view; check Verdict line or use --diff for gating).
     Diff mode: zero regressions between base and head receipts.
  1  Invalid flags or missing/malformed receipt JSON
  2  Diff mode only: one or more regressions detected
";

const HELP_WAIVE: &str = "\
deslop waive — record an explicit rule exception with a required technical justification

USAGE
  deslop waive <RULE_ID> --reason \"<why this exception is safe (>= 12 chars)>\" [options]

OPTIONS
  --file <relpath>       Limit waiver to a single workspace-relative POSIX file path (for example src/lib.rs)
  --expires <YYYY-MM-DD> Automatically fail with CORE_EXPIRED_WAIVER after this date
  --cwd <dir>            Target repository directory (default: current directory '.')
  --json                 Emit JSON record

NOTE
  Placeholder reasons like \"fix\", \"todo\", or \"needed\" are rejected. Any active waiver
  marks future receipts TAINTED until the underlying code is fixed cleanly.

EXIT CODES
  0  Waiver validated and recorded in .deslop/waivers.json
  1  Unknown rule, trivial reason, invalid date, or corrupt existing waivers file
";

const HELP_DEPS: &str = "\
deslop deps — inspect Cargo.lock and workspace Cargo.toml manifests

FLAGS
  --cwd <dir>   Target repository directory (default: current directory '.')
  --json        Emit JSON report (`total_packages`, `duplicate_crates`, `native_tls_crates`, `git_crates`, `declared_features`)
";

const HELP_DSM: &str = "\
deslop dsm — render workspace Dependency Structure Matrix (DSM) and verify crate layering

WHAT IT SHOWS
  Prints a square crate adjacency matrix where row i depends on column j (`X` below the diagonal,
  `.` on the diagonal). Any `X` on or above the diagonal indicates an upward or cyclic dependency.
  Also prints per-crate coupling metrics: Ca (fan-in), Ce (fan-out), and instability I = Ce/(Ca+Ce).

HOW `crate_order` WORKS
  Set `crate_order = [\"core-contract\", ...]` in `deslop.toml` to lock an explicit topological order
  both across layers and within each layer (`CORE_BOUNDARY_DAG` enforces it during `check` and `gate`).

FLAGS
  --cwd <dir>   Target repository directory (default: current directory '.')
  --json        Emit JSON report (`order`, `matrix`, `upper_violations`, `metrics`)

EXIT CODES
  0  Workspace is strictly lower-triangular (0 upper-triangular violations)
  1  Invalid flags or malformed `deslop.toml`
  2  One or more upper-triangular DSM violations detected
";

const HELP_TIMINGS: &str = "\
deslop timings — rank slowest crates from `cargo build --timings` and flag duplicate versions

FLAGS
  --file <path>  Explicit path to cargo-timing*.html (auto-discovers from CARGO_TARGET_DIR or
                 target/cargo-timings/ otherwise; generate via `cargo build --timings`)
  --cwd <dir>    Target repository directory (default: current directory '.')
  --json         Emit JSON report
";

const HELP_SELFTEST: &str = "\
deslop selftest — plant broken and clean fixtures to verify deslop rules and receipt diffs (phase: verify)

FLAGS
  --keep   Preserve the temporary scratch directory on disk for manual inspection
  --json   Emit structured JSON report

WHAT IT PROVES
  Plants known defects (hardcoded secrets, trivial waivers, unwrap, poisoned lock `.into_inner()`,
  `#![deny(warnings)]`, `&String` params, bare `#[ignore]`, Go/TS/Wire slop, and tainted receipt diffs)
  and verifies every broken fixture fails on its exact expected check while every clean counterpart passes.

EXIT CODES
  0  Every planted defect was caught and every clean counterpart passed
  2  One or more planted defects missed or triggered a false positive
";

const HELP_AI: &str = "\
deslop ai — sync multi-agent harness plugins, inspect offline crate APIs, and build copy-clarity packets

USAGE
  deslop ai sync [--check] [--out <dir> | --cwd <dir>] [--json]
  deslop ai review-copy [--json]
  deslop ai crate-context [--crate <name>] [--cwd <dir>] [--write] [--json]

FLAGS
  --check         Verify generated files match canonical ai/ sources without modifying disk
  --out <dir>     Output repository directory (alias: `--cwd <dir>`; default: current directory '.')
  --crate <name>  Inspect a workspace or cached $CARGO_HOME dependency's real `pub` API & features offline
  --write         Write generated project context to `.deslop/crate-context.md` (with `crate-context`)
  --json          Emit JSON report

SUBCOMMANDS
  sync           Generate (or verify with --check) plugin manifests, skills, Codex invocation policies
                 (agents/openai.yaml), and agent files for Antigravity, Claude Code, Codex, and Cursor
  review-copy    Print all CLI help, rules, principles, and skills as one packet for blind third-party review
  crate-context  Analyze Cargo.toml and Cargo.lock offline (or inspect `--crate <name>` source APIs directly)

EXIT CODES
  0  Completed cleanly (or all generated files match canonical ai/ under --check)
  1  Invalid flags, missing Cargo.toml/cached crate, or filesystem I/O error
  2  Generated files are out of sync under `--check` (re-run `deslop ai sync` without `--check`)
";

const HELP_MCP: &str = "\
deslop mcp — run the stdio MCP server or manage client registrations

USAGE
  deslop mcp [serve]
  deslop mcp print [--client claude|codex|cursor|antigravity|all]
  deslop mcp status [--json]
  deslop mcp install --provider claude|codex|cursor|antigravity|all [--scope user|project|local] [--dry-run] [--json]
  deslop mcp uninstall --provider claude|codex|cursor|antigravity|all [--scope user|project|local] [--dry-run] [--json]

WHAT THE SERVER EXPOSES
  Tools: deslop_doctor, deslop_check, deslop_gate, deslop_inspect, deslop_deps,
         deslop_ai_sync, deslop_review_copy, deslop_selftest, and deslop_crate_context.
         (Waivers are intentionally human-only via CLI `deslop waive`.)
  Prompts: rust_metacognition, rust_review, rust_port, deletion_first_audit, copy_clarity_review.
";

const HELP_HOOK: &str = "\
deslop hook — run native agent Stop-Gate hooks or print client config snippets

USAGE
  deslop hook stop-gate [--cwd <dir>] [--session-id <id>] [--scope changed-lines|changed|full]
                        [--strict] [--force] [--max-rounds <1..=32>] [--state-dir <dir>]
  deslop hook print [--client claude|codex|all]

HOW STOP-GATE WORKS
  Opt-in per repository: returns `{}` immediately unless `deslop.toml` sets `[gate] stop_gate = true`
  (or `--force` is passed). Reads optional Claude/Codex JSON payloads on stdin and writes session
  state outside the repository so `git status` stays clean.
  Anti-loop escape valve: identical consecutive findings or reaching `stop_gate_max_rounds` (default: 5)
  switches from `decision: \"block\"` to a non-blocking `systemMessage`.
";
