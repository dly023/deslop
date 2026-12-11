# `deslop`

A lean, high-performance Rust engineering harness that stops AI-generated code slop, architectural drift, security hazards, and dishonest verification across **Rust**, **Go**, **TypeScript**, and cross-language backend↔frontend contracts.

## What Makes It Different

1. **Lean, Evidence-Based Dependencies & Pure Safe Rust**: Uses only audited permissive crates with measurable correctness or speed wins, keeps our own codebase `#![forbid(unsafe_code)]`, enforces a strict lower-triangular crate DSM, and compiles in seconds.
2. **Four Verification Layers**:
   - **`D0` (Pure Static, sub-second / `< 500ms`, zero compiler or AI)**: 66 deterministic rules across `CORE_*` (8), `RUST_*` (36), `GO_*` (9, including `.go-arch-lint.yml` v3 checks), `TS_*` (9), and `WIRE_*` (4), plus strict `deslop.toml` crate-layer boundaries.
   - **`D1` (Compiler & Toolchain)**: Integrates feature-aligned `cargo fmt`/`clippy`/`test`/`nextest`/`doc` (`RUSTDOCFLAGS=-D warnings`)/`cargo-deny`/`cargo-machete`/`deslop-please`, `gofmt`/`go vet`/`go test -race`/`golangci-lint`/`go-arch-lint`/`govulncheck`, and `tsc`/`oxlint`/`biome`/`eslint`/`knip`.
   - **`D2` (Runtime & Formal)**: Bounded resource limits, race tests, `deslop selftest` live planted-defect verification, and **Able-to-fail** (proven to fail loudly on a real broken example before trusting a pass) formal/invariant checks with sync-commit drift tracking.
   - **`A1` (AI Cognitive & Copy Clarity)**: Concise engineering principles, 3-layer Rust metacognition & review/port playbooks, offline crate-context generation (`deslop ai crate-context`), deletion-first audits, blinded evaluation hygiene, multi-harness plugin generation (10 skills), and an independent third-party `copy-clarity-reviewer` subagent.
3. **Honest Verification Receipts**: Missing optional tools mark the run `DEGRADED` and mark `.deslop/receipt.json` `TAINTED`. Active waivers, expired waivers, uncommitted git trees, and unverified `unsafe` blocks also taint the receipt so reviewers never mistake skipped checks for green builds.
4. **Self-Explanatory Copy Everywhere**: Every rule, error, CLI help page, and receipt clearly prints **What failed**, **Why it matters**, and **Exact Fix instructions**.

## Quickstart

```bash
# Install the CLI binary (or build with `cargo build --release` and invoke `./target/release/deslop`)
cargo install --path crates/cli-app

# 1. Diagnose local tools and compiler-cache conflicts (phase: init)
deslop doctor

# 2. Preview and initialize starter configs & hooks (phase: init)
deslop init
deslop init --apply

# 3. Run sub-second static checks on every edit/commit (phase: pre-commit)
deslop check --changed --strict

# 4. Run full verification gate and record an honest receipt (phase: post-build)
deslop gate --phase post-build --strict --receipt .deslop/receipt.json

# 5. Run live planted-defect selftest to prove the harness catches real bugs
deslop selftest

# 6. Diff a PR head receipt against a receipt captured on your base branch (phase: pre-pr)
# (First capture `base-receipt.json` on main/base with: deslop gate --receipt base-receipt.json)
deslop inspect --diff base-receipt.json .deslop/receipt.json
```

## AI Agent Harness & MCP Integration (Antigravity / Claude Code / Codex / Cursor)

Canonical principles, skills, and reviewer agents live in `ai/`. Sync manifests and multi-harness plugin files deterministically, inspect local crate APIs offline, and connect the MCP server (9 read/verify tools + 5 guided prompts; waivers stay human-only in the CLI):

```bash
deslop ai sync                            # generate plugin.json, .claude-plugin/, .cursor-plugin/, skills/, agents/
deslop ai sync --check                    # verify zero drift in CI
deslop ai crate-context --write           # emit edition, MSRV, dependencies & ecosystem guidance to .deslop/crate-context.md
deslop ai crate-context --crate serde     # inspect real pub API & features offline from workspace or $CARGO_HOME
deslop mcp print --client all             # print exact stdio MCP config snippets for Claude, Codex, Cursor & Antigravity
deslop mcp install --provider all --dry-run
deslop mcp                                # run the Model Context Protocol (MCP) server over stdio JSON-RPC 2.0
```

## Developing `deslop` itself

Run this once after cloning to enforce dogfooded git hooks:

```bash
git config core.hooksPath .githooks
```

- `pre-commit`: runs `deslop check --strict` before every commit.
- `pre-push`: runs `deslop gate --phase post-build --strict --require-untainted` and refuses to push unless the receipt is `CLEAN (UNTAINTED)`.

For full crate layering and design invariants, see [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md).
