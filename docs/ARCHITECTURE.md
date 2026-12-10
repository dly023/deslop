# `deslop` Architecture Specification

`deslop` is a zero-dependency Rust engineering harness that catches AI-generated code slop, architectural drift, security hazards, and dishonest verification before bad code enters git history.

## 1. Four Verification Layers

| Layer | Name | Speed & Determinism | Purpose |
|---|---|---|---|
| `D0` | Pure Static | `< 500ms`, zero AI, zero compiler | Catch anti-cheat suppressions, hardcoded secrets, blocking-in-async, unbounded queues, missing files, and unclear error copy before compiling. |
| `D1` | Compiler & Toolchain | Seconds, deterministic build tools | Run `cargo fmt --check`, `cargo clippy -D warnings`, `cargo test` / `nextest`, `cargo-deny`, `cargo-machete`, `deslop-please`, `golangci-lint`, `go vet`, `tsc`, and `eslint`/`knip`. |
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
  - `core-contract`: Typed schemas (`Finding`, `RuleSpec`, `Waiver`, `VerificationReceipt`, `Phase`, `Layer`, `Lang`), standard JSON (RFC 8259) parser/serializer, fast non-cryptographic 64-bit hashing (FNV-1a), UTC ISO-8601 dates, atomic writes, and bounded subprocess execution.
  - `core-ratchet`: Monotonic debt ratchets (legacy issue limits that can only shrink, never grow; auto-tighten to zero when cleaned; fail on stale paths or missing-tool false greens) and anti-trivial-reason waiver validation with expiration and stale-waiver detection.
  - `core-receipt`: Builds tamper-evident verification receipts (`tainted: true` whenever any step is skipped, degraded due to a missing tool, waived, expired, unverified `unsafe`, or run on uncommitted changes), diffs base vs. head receipts for regressions, and renders Human / JSON / SARIF 2.1.0 (GitHub/IDE code-scanning format) / GitHub Annotations output.
  - `core-scanner`: Symlink-safe parallel file walker + universal `D0` rules (secrets, oversized files, trivial inline waivers, non-atomic secret writes, bare/unhelpful error strings, and crate-layer dependency graph enforcement).
  - `core-runner`: `LanguagePack` trait and orchestrator dispatching `check`, `gate`, and `doctor` across enabled packs.
- **Layer 1 — Language & Boundary Packs (`pack-*`)**
  - `pack-rust`: Flagship 29-rule static scanner (`unwrap`, `panic!`, `Drop` panics, undocumented `unsafe`, lock-across-`.await`, blocking I/O in async, unread pipes, unbounded decompression against ZIP bombs, SQLite deferred write transactions, duplicate `Cargo.lock` semver analyzer, build timing correlator) + `D1` gate + `init`/`doctor`.
  - `pack-go`: 9 static D0 rules + zero-dependency `.go-arch-lint.yml` v3 import-boundary enforcement + `D1` (`gofmt`, `go vet`, `go test -race`, `golangci-lint`, `go-arch-lint`, `govulncheck`) + `init`/`doctor`.
  - `pack-ts`: 9 static D0 rules (`any`, unjustified suppressions, empty catch, fallback secrets, console, JSON deep clone, `.sort()`, async-without-await, voided promises) + `D1` (`tsc`, `oxlint`/`biome`/`eslint`, `knip`) + `init`/`doctor`.
  - `pack-wire`: 4 cross-language contract rules: `WIRE_EXHAUSTIVE_DESTRUCTURE` (forbids wildcard `..` on data-transfer objects (DTOs)), `WIRE_STRINGLY_JSON_SCRAPE` (forbids repeated raw `.get("key")` scraping), `WIRE_RAW_RPC_CALL` (forbids ad-hoc `fetch("/api/...")` outside `wire_client_dirs`), and `WIRE_ORPHAN_EVENT_TOPIC` (catches frontend event listeners whose topic is never emitted by the backend).
- **Layer 2 — AI Cognitive Harness (`ai-harness`)**
  - Canonical `ai/` principles, blinded eval rubric, independent `copy-clarity-reviewer` agent, 7 workflow/verification skills, copy-review packet builder, and deterministic multi-harness sync for Antigravity, Claude Code, Codex, and Cursor (`deslop ai sync [--check]`).
- **Layer 3 — MCP Server (`mcp-server`)**
  - Zero-dependency Model Context Protocol (MCP) server over newline-delimited standard input/output (stdio) JSON-RPC 2.0 exposing `deslop_*` tools directly to coding agents without duplicating business logic.
- **Layer 4 — CLI Entrypoint (`cli-app`, `deslop` binary)**
  - Self-explanatory developer and CI CLI uniting all packs, harness generation, and MCP serving.

## 4. Two Foundational Invariants

1. **Able to fail**: Every static rule, build check, and formal property must ship with both a broken negative test proving it fails loudly on real bad code and a clean positive test proving it stays quiet on clean code.
2. **Self-explanatory copy ("不言自明")**: Every rule specification, diagnostic (`What` / `Why` / `Fix`), CLI help page, error message, and receipt summary must tell a reader in plain language *what happened*, *why it matters*, and *the exact command or edit that fixes it*—without forcing anyone to read source code or guess next steps.
