# `deslop` Architecture Specification

`deslop` is a zero-dependency Rust engineering harness that catches AI-generated code slop, architectural drift, security hazards, and dishonest verification before bad code enters git history.

## 1. Four Verification Layers

| Layer | Name | Speed & Determinism | Purpose |
|---|---|---|---|
| `D0` | Pure Static | `< 500ms`, zero AI, zero compiler | Catch anti-cheat suppressions, hardcoded secrets, blocking-in-async, unbounded queues, missing files, and unclear error copy before compiling. |
| `D1` | Compiler & Toolchain | Seconds, deterministic build tools | Run `cargo fmt --check`, `cargo clippy -D warnings`, `cargo test` / `nextest`, `cargo doc` (`RUSTDOCFLAGS=-D warnings`), `cargo-deny`, `cargo-machete`, `deslop-please`, `golangci-lint`, `go vet`, `tsc`, and `eslint`/`knip` (honoring `deslop.toml` feature flags). |
| `D2` | Runtime & Formal | Seconds–minutes | Bound resource lifecycles, race detection (`go test -race`), formal state-machine models, and `unsafe` verifiers (`miri`/`kani`). |
| `A1` | AI Cognitive & Copy Clarity | Pre-PR review | Audit architectural intent, deletion-first simplification, cross-boundary semantics, and whether every user-facing message is self-explanatory. |

## 2. Four Lifecycle Phases

1. **`init` / `doctor`**: Run once when onboarding a repository or debugging local environment conflicts (for example, conflicting `RUSTC_WRAPPER` settings or missing linters).
2. **`pre-commit`**: Run `D0` fast static checks (`deslop check`) on every edit or commit so broken patterns fail in under a second.
3. **`post-build`**: Run `D0` + `D1` (`deslop gate --phase post-build --receipt .deslop/receipt.json`) after compiling to prove formatting, lints, tests, dependencies, and module boundaries passed without hidden waivers or missing tools.
4. **`pre-pr`**: Compare base vs. head receipts (`deslop inspect --diff base.json head.json`) and run `A1` review before merging so no regressions, new waivers, or dirty-tree receipts slip through.

## 3. Strictly Layered One-Way Crate Graph (Lower-Triangular, `crates/<domain>-<name>`)

Dependencies may only flow strictly downward across layers, never sideways between `pack-*` siblings and never upward:

- **Layer 0 — Language-Agnostic Core (`core-*`)**
  - `core-contract`: Typed schemas (`Finding`, `RuleSpec`, `Waiver`, `VerificationReceipt`, `TestCounts`, `RustFeatureSelection`, `Phase`, `Layer`, `Lang`), standard JSON (RFC 8259) parser/serializer, FNV-1a-64 hashing, UTC ISO-8601 dates, atomic writes, and bounded subprocess execution.
  - `core-ratchet`: Monotonic debt ratchets and anti-trivial-reason waiver validation with expiration and stale-waiver detection.
  - `core-receipt`: Builds tamper-evident verification receipts (`tainted: true` whenever skipped, degraded, waived, expired, unverified `unsafe`, or dirty), tracks executed/ignored `TestCounts` to catch silent test deletion or `#[ignore]` creep in `deslop inspect --diff`, and renders Human / JSON / SARIF 2.1.0 / GitHub Annotations output.
  - `core-scanner`: Symlink-safe parallel file walker + universal `D0` rules and crate-layer dependency graph enforcement.
  - `core-runner`: `LanguagePack` trait, SSOT `doctor` / `selftest` report renderers, `check`/`gate`/`doctor` orchestrator, and live `deslop selftest` defect-catching verification.
- **Layer 1 — Language & Boundary Packs (`pack-*`)**
  - `pack-rust`: Flagship 36-rule static scanner (`unwrap`, `panic!`, `Drop` panics, undocumented `unsafe`, lock-across-`.await`, blocking I/O in async, unread pipes, unbounded decompression, SQLite deferred write transactions, `#![deny(warnings)]`, `#[allow]` over `#[expect]`, `&String`/`&Vec`/`&Box` params, glob imports, poisoned lock `.into_inner()`, `mem::forget`, bare `#[ignore]`, duplicate `Cargo.lock` semver/git/feature analyzer, offline crate-context & `$CARGO_HOME/registry/src` `pub` API inspector, build timing correlator) + `RustFeatureSelection`-aligned `D1` gate + `init`/`doctor` (`rust-analyzer` & `kache`/worktree probes).
  - `pack-go`: 9 static D0 rules + zero-dependency `.go-arch-lint.yml` v3 import-boundary enforcement + `D1` (`gofmt`, `go vet`, `go test -race`, `golangci-lint`, `go-arch-lint`, `govulncheck`) + `init`/`doctor`.
  - `pack-ts`: 9 static D0 rules (`any`, unjustified suppressions, empty catch, fallback secrets, console, JSON deep clone, `.sort()`, async-without-await, voided promises) + `D1` (`tsc`, `oxlint`/`biome`/`eslint`, `knip`) + `init`/`doctor`.
  - `pack-wire`: 4 cross-language contract rules (`WIRE_EXHAUSTIVE_DESTRUCTURE`, `WIRE_STRINGLY_JSON_SCRAPE`, `WIRE_RAW_RPC_CALL`, `WIRE_ORPHAN_EVENT_TOPIC`).
- **Layer 2 — AI Cognitive Harness (`ai-harness`)**
  - Canonical `ai/` principles (including Two-Layer Architecture), blinded eval rubric, independent `copy-clarity-reviewer` agent, 10 workflow/verification skills, copy-review packet builder, and deterministic multi-harness sync (`deslop ai sync [--check]`).
- **Layer 3 — MCP Server (`mcp-server`)**
  - Zero-dependency MCP server over stdio JSON-RPC 2.0 (`2024-11-05` & `2025-06-18`, `outputSchema`, `annotations`, `structuredContent`, `prompts/list` + `prompts/get` across 5 prompts, and 9 read/verify `deslop_*` tools — deliberately excluding agent-issued waivers, which remain human-only CLI governance).
- **Layer 4 — CLI Entrypoint (`cli-app`, `deslop` binary)**
  - Vertical-sliced CLI uniting all packs, `deslop selftest`, `deslop ai crate-context [--crate <name>]`, `deslop waive` (human-only), and `deslop mcp [serve|print|status|install|uninstall]`.

## 4. Two Foundational Invariants

1. **Able to fail**: Every static rule, build check, and formal property must ship with both a broken negative test proving it fails loudly on real bad code and a clean positive test proving it stays quiet on clean code.
2. **Self-explanatory copy ("不言自明")**: Every rule specification, diagnostic (`What` / `Why` / `Fix`), CLI help page, error message, and receipt summary must tell a reader in plain language *what happened*, *why it matters*, and *the exact command or edit that fixes it*—without forcing anyone to read source code or guess next steps.
