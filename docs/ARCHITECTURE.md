# `deslop` Architecture Specification

`deslop` is a lean, evidence-based Rust engineering harness that catches AI-generated code slop, architectural drift, security hazards, and dishonest verification before bad code enters git history.

## 1. Four Verification Layers

| Layer | Name | Speed & Determinism | Purpose |
|---|---|---|---|
| `D0` | Pure Static | `< 500ms`, zero AI, zero compiler | Catch anti-cheat suppressions, hardcoded secrets, blocking-in-async, unbounded queues, missing files, and unclear error copy before compiling. |
| `D1` | Compiler & Toolchain | Seconds, deterministic build tools | Run `cargo fmt --check`, `cargo clippy -D warnings`, `cargo test` / `nextest`, `cargo doc` (`RUSTDOCFLAGS=-D warnings`), `cargo-deny`, `cargo-machete`, `deslop-please`, `golangci-lint`, `go vet`, `tsc`, and `eslint`/`knip` (honoring `deslop.toml` feature flags). |
| `D2` | Runtime & Formal | Seconds–minutes | Bound resource lifecycles, race detection (`go test -race`), formal state-machine models (`tla-ts`), and `unsafe` verifiers (`miri`/`kani`). |
| `A1` | AI Cognitive & Copy Clarity | Pre-PR review | Audit architectural intent, deletion-first simplification, cross-boundary semantics, and whether every user-facing message is self-explanatory. |

## 2. Four Lifecycle Phases

1. **`init` / `doctor`**: Run once when onboarding a repository or debugging local environment conflicts (for example, conflicting `RUSTC_WRAPPER` settings or missing linters).
2. **`pre-commit`**: Run `D0` fast static checks (`deslop check`) on every edit or commit so broken patterns fail in under a second.
3. **`post-build`**: Run `D0` + `D1` (`deslop gate --phase post-build --receipt .deslop/receipt.json`) after compiling to prove formatting, lints, tests, dependencies, and module boundaries passed without hidden waivers or missing tools.
4. **`pre-pr`**: Compare base vs. head receipts (`deslop inspect --diff base.json head.json`) and run `A1` review before merging so no regressions, new waivers, or dirty-tree receipts slip through.

## 3. Strictly Layered One-Way Crate Graph (Lower-Triangular, `crates/<domain>-<name>`)

Dependencies may only flow strictly downward across layers, never sideways between `pack-*` siblings and never upward:

- **Layer 0 — Language-Agnostic Core (`core-*`)**
  - `core-contract`: Typed schemas (`Finding`, `RuleSpec`, `Waiver`, `VerificationReceipt`, `TestCounts`, `RustFeatureSelection`, `Phase`, `Layer`, `Lang`), `serde`-backed JSON/TOML schemas, FNV-1a-64 hashing, UTC ISO-8601 dates, and `deslop.toml` configuration contracts (structured `[rust]`, `[go]`, `[ts]`, `[wire]`, `[gate]` sub-tables alongside backwards-compatible flat keys).
  - `core-io`: Isolated OS I/O & process boundary (symlink-safe `atomic_write`, path normalization, terminal ANSI/bidi sanitization, bounded subprocess execution with `8 MiB` pipe draining and `probe_tool`).
  - `core-ratchet`: Monotonic debt ratchets and anti-trivial-reason waiver validation with expiration and stale-waiver detection.
  - `core-receipt`: Builds tamper-evident verification receipts (`tainted: true` whenever skipped, degraded, waived, expired, unverified `unsafe`, or dirty), tracks executed/ignored `TestCounts` to catch silent test deletion or `#[ignore]` creep in `deslop inspect --diff`, and renders Human / JSON / SARIF 2.1.0 / GitHub Annotations output.
  - `core-scanner`: Symlink-safe parallel file walker + `WorkspaceSnapshot`/`WorkspaceRoots` single-walk discovery + line-level `git_diff` (`--changed-lines` / `--base <rev>`) + AST alpha-renaming `fingerprint` engine + universal `D0` rules, `deslop dsm` coupling/matrix diagnostics, and strict lower-triangular `crate_order` + `layer_order` + configurable `isolated_layers` dependency enforcement.
  - `core-runner`: `LanguagePack` trait (single-pass `scan_static -> PackScan`, snapshot-aware hooks, optional `analyze_dependencies` / `inspect_package_context` capabilities), SSOT `doctor` / `selftest` report renderers, single-walk `check`/`gate`/`doctor`/`init` orchestrator (configurable `[gate].step_timeout_ms`), native anti-loop `stop_gate` hook runner, and live `deslop selftest` defect-catching verification.
- **Layer 1 — Language & Boundary Packs (`pack-*`)**
  - `pack-rust`: Flagship 40-rule static scanner (`unwrap`, `panic!`, `Drop` panics, undocumented `unsafe`, UTF-8 byte-slice guards, `reqwest` client timeout & unbounded `to_bytes` checks, lock-across-`.await`, blocking I/O in async, unread pipes, unbounded decompression, SQLite deferred write transactions, `#![deny(warnings)]`, `#[allow]` over `#[expect]`, `&String`/`&Vec`/`&Box` params, glob imports, poisoned lock `.into_inner()`, `mem::forget`, bare `#[ignore]`, intra-crate AST alpha-renaming duplicate private helpers, duplicate `Cargo.lock` semver/git/feature analyzer, offline crate-context & `$CARGO_HOME/registry/src` `pub` API inspector, build timing correlator) + `RustFeatureSelection`-aligned `D1` gate (`cargo-shear` / `cargo-machete` + `pre-pr` `cargo-semver-checks`) + target-triggered `D2` (`rust_kani` on `pre-pr` when `#[kani::proof]` harnesses exist) + `init`/`doctor` (`rust-analyzer`, conditional `cargo-kani`, & `kache`/worktree probes).
  - `pack-go`: 20 static D0 rules (including background goroutine UI mutations, render-body signal writes, stale retained reactive UI keys, and intra-package AST alpha-renaming duplicate unexported helpers) + self-contained `.go-arch-lint.yml` v3 import-boundary enforcement (root & nested Go modules in monorepos) + `D1` (`gofmt`, `go vet`, auto-detected `mygo vet`, conditional `go test -tags ios`, `go test -race -shuffle=on -count=1`, `golangci-lint`, `deadcode`, `go-arch-lint`, `govulncheck`, `pre-pr` `capslock`/`nilaway`) + `init`/`doctor`.
  - `pack-ts`: 13 static D0 rules (`any`, double-cast `as unknown as` laundering, `ts_layer_order` module architecture boundaries, unjustified suppressions, empty catch, redundant rethrow catch, fallback secrets, console, JSON deep clone, `.sort()`, async-without-await, voided promises, intra-package AST alpha-renaming duplicate private helpers) + `D1` (`tsc`, `oxlint`/`biome`/`eslint`, `knip`) + target-triggered `D2` (`ts_tla` on `pre-pr` via `tla-ts` over `*.tla.{ts,tsx,mts,js,mjs}`, `*.tla`+`.cfg`, or `ts_tla_specs`, honoring `exclude_dirs` and failing loudly on missing paths) + `init`/`doctor` & receipt provenance (`tla` probe across monorepo sub-packages).
  - `pack-wire`: 4 cross-language contract rules (`WIRE_EXHAUSTIVE_DESTRUCTURE`, `WIRE_STRINGLY_JSON_SCRAPE`, `WIRE_RAW_RPC_CALL`, `WIRE_ORPHAN_EVENT_TOPIC`).
- **Layer 2 — AI Cognitive Harness (`ai-harness`)**
  - Canonical `ai/` principles (including Two-Layer Architecture — Abstract Contracts, Not Processes, with the co-change test — and Dependency Policy), blinded eval rubric, independent `copy-clarity-reviewer` agent, 10 workflow/verification skills, copy-review packet builder, and deterministic multi-harness sync (`deslop ai sync [--check]`).
- **Layer 3 — MCP Server (`mcp-server`)**
  - Capability-decoupled in-process stdio JSON-RPC 2.0 MCP server with zero compile-time dependency on any `pack-*` crate (dispatches `deslop_deps` and `deslop_crate_context` through injected `&[&dyn LanguagePack]` capabilities; `2024-11-05` & `2025-06-18`, bounded `4 MiB` frames, `outputSchema`, `annotations`, `structuredContent`, `prompts/list` + `prompts/get` across 5 prompts, and 9 read/verify `deslop_*` tools — deliberately excluding agent-issued waivers, which remain human-only CLI governance).
- **Layer 4 — CLI Entrypoint (`cli-app`, `deslop` binary)**
  - Vertical-sliced CLI assembling the single `packs` list, `deslop dsm`, `deslop selftest`, `deslop ai crate-context [--crate <name>]`, `deslop waive` (human-only), and 4-client `deslop mcp [serve|print|status|install|uninstall]` (`claude`, `codex`, and atomic non-destructive JSON `cursor` & `antigravity`).

## 4. Dependency Policy & Lower-Triangular DSM (`crate_order`)

- **Dependencies by Evidence**: External crates (`serde`, `serde_json`, `toml`, `ignore`, `rayon`, `wait-timeout`, `syn`, `proc-macro2`, plus leaf-only `oxc_parser` in `pack-ts` and `tree-sitter-go` in `pack-go`) replace brittle hand-rolled parsers/walkers/polling where they deliver measurable speed or spec correctness, pass `cargo-deny` permissive-license & advisory checks, and sit at the lowest layer that actually needs them. Heavy parsers stay in leaf `pack-*` crates and never bloat `core-contract`; `scan_manifest.rs` intentionally remains lexical so D0 findings preserve exact TOML line numbers. Workspace source keeps `unsafe_code = "forbid"`.
- **AST + Lexical Fallback Hybrid (`pack-rust`, `pack-ts`, `pack-go`)**:
  - `pack-rust` parses each Rust source file once via `syn::parse_file` (with `proc-macro2` `span-locations`) to drive region classification (`ast/regions`: `#[cfg(..test..)]` outside `not(...)`, `#[*::test]`, `impl Drop`), multi-line signature rules (`ast/rules`), async safety checks (`ast/async_rules`), bounded best-effort container macro descent (`ast/macro_descent`: `cfg_if!`, `select!`, `join!`, item/stmt wrappers without `cargo expand`), and public crate API extraction (`local_api/surface` with one-level `pub mod` descent). Non-container `macro_rules!` bodies and custom DSL macros remain covered only by the lexical rules.
  - `pack-ts` parses `.ts`/`.tsx` via `oxc_parser` (`TS_EXPLICIT_ANY`, `TS_EMPTY_CATCH`, scope-bounded `TS_ASYNC_NO_AWAIT`, `TS_VOIDED_PROMISE`, `TS_CONSOLE_IN_PROD`, `TS_JSON_DEEP_CLONE`, `TS_SORT_NO_COMPARATOR`, `TS_HARDCODED_FALLBACK_SECRET`) plus raw-line `TS_SUPPRESSION_NO_REASON`.
  - `pack-go` parses `.go` via `tree-sitter-go` (scope-accurate `GO_DEFER_IN_LOOP` and `GO_TIME_AFTER_IN_LOOP` resetting loop depth inside closures, per-function `GO_UNREAD_CMD_PIPE` and `GO_TICKER_NO_STOP`, multi-line HTTP handler `GO_BG_CONTEXT_IN_HANDLER`, `GO_IGNORED_ERROR`, `GO_PROD_PANIC`, `GO_OS_EXIT_IN_LIB`, `GO_HTTP_DEFAULT_CLIENT`, `GO_HTTP_CLIENT_NO_TIMEOUT`, `GO_UNBOUNDED_HTTP_READ`, `GO_UNBOUNDED_EXEC_COMMAND`, `GO_ERRORF_NO_WRAP`, `GO_SQL_STRING_CONCAT`, `GO_SILENT_RECOVER`).
  - Whenever any `.rs`, `.ts`/`.tsx`, or `.go` file has syntax errors or incomplete edits, each pack transparently falls back to its line-oriented lexical scanner without aborting `D0` checks. Live `deslop selftest` (`90/90`) covers every `CORE_*` (11) + pack (76) rule + 3 receipt regression probes, and `.cargo/mutants.toml` (`cargo mutants`) tracks mutation coverage across trust-core and Rust AST modules.
- **Lower-Triangular DSM & `crate_order`**: Every crate in `deslop.toml`'s `crate_order` must depend strictly on earlier crates so the 13×13 Dependency Structure Matrix has zero upper-triangular entries (verified via `deslop dsm` and enforced in `D0` by `CORE_BOUNDARY_DAG`).

## 5. Two Foundational Invariants

1. **Able to fail**: Every static rule, build check, and formal property must ship with both a broken negative test proving it fails loudly on real bad code and a clean positive test proving it stays quiet on clean code.
2. **Self-explanatory copy ("不言自明")**: Every rule specification, diagnostic (`What` / `Why` / `Fix`), CLI help page, error message, and receipt summary must tell a reader in plain language *what happened*, *why it matters*, and *the exact command or edit that fixes it*—without forcing anyone to read source code or guess next steps.
