# `deslop`

A zero-dependency Rust engineering harness that stops AI-generated code slop, architectural drift, security hazards, and dishonest verification across **Rust**, **Go**, **TypeScript**, and cross-language backend↔frontend contracts.

## What Makes It Different

1. **Zero External Dependencies, Pure Rust**: Compiles fast (`< 2s`), contains zero `unsafe` code, and requires zero network access.
2. **Four Verification Layers**:
   - **`D0` (Pure Static, sub-second / `< 500ms`, zero compiler or AI)**: 59 deterministic rules across `CORE_*` (8), `RUST_*` (29), `GO_*` (9, including `.go-arch-lint.yml` v3 checks), `TS_*` (9), and `WIRE_*` (4), plus strict `deslop.toml` crate-layer boundaries.
   - **`D1` (Compiler & Toolchain)**: Integrates `cargo fmt`/`clippy`/`test`/`nextest`/`cargo-deny`/`cargo-machete`/`deslop-please`, `gofmt`/`go vet`/`go test -race`/`golangci-lint`/`go-arch-lint`/`govulncheck`, and `tsc`/`oxlint`/`biome`/`eslint`/`knip`.
   - **`D2` (Runtime & Formal)**: Bounded resource limits, race tests, and **Able-to-fail** (proven to fail loudly on a real broken example before trusting a pass) formal/invariant checks with sync-commit drift tracking.
   - **`A1` (AI Cognitive & Copy Clarity)**: Concise engineering principles, deletion-first playbooks, blinded evaluation hygiene, multi-harness plugin generation, and an independent third-party `copy-clarity-reviewer` subagent.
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

# 5. Diff a PR head receipt against a receipt captured on your base branch (phase: pre-pr)
# (First capture `base-receipt.json` on main/base with: deslop gate --receipt base-receipt.json)
deslop inspect --diff base-receipt.json .deslop/receipt.json
```

## AI Agent Harness Integration (Antigravity / Claude Code / Codex / Cursor)

Canonical principles, skills, and reviewer agents live in `ai/`. Sync manifests and multi-harness plugin files deterministically:

```bash
deslop ai sync          # generate plugin.json, .claude-plugin/, .cursor-plugin/, skills/, agents/
deslop ai sync --check  # verify zero drift in CI
deslop mcp              # run the Model Context Protocol (MCP) server over stdio JSON-RPC 2.0
```

For full crate layering and design invariants, see [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md).
