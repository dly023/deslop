---
name: deslop-router
description: Route engineering tasks to the right deslop workflow playbook, verification checks, and harness conventions.
disable-model-invocation: true
---

# `deslop` Engineering Router

Before editing code, state the concrete goal, identify the minimal set of files impacted, and match the task to a workflow below.

## Playbook Matrix

| Task Type | Mandatory First Check | Workflow Steps |
|---|---|---|
| **Rust design / borrow error** | Run `deslop ai crate-context` & `deslop deps` | Read `/rust-metacognition` -> trace Domain -> Design -> Mechanics (never `.clone()` first) -> implement -> `deslop check --strict` |
| **Rust code review** | Run `deslop check --strict` & `deslop ai crate-context` | Read `/rust-review` -> run `fmt`/`clippy`/`test` -> audit Soundness -> Errors -> API -> Idioms -> Docs/Tests -> emit tiered report |
| **Language-to-Rust port** | Capture original behavior / tests first | Read `/rust-port` -> inventory observable behavior & obligations -> port tests first -> design idiomatic Rust API -> verify parity + `PORTING.md` + `deslop gate --strict` |
| **Bug fix** | Write a failing reproduction first (**Able to fail**) | Inspect producer -> transport -> consumer -> reproduce failing test -> minimal root-cause fix -> `deslop check --strict` -> `deslop gate --receipt` |
| **Feature from contract** | Define typed schema/enum in single contract crate first | Add typed contract -> update producers & exhaustive destructurers -> add Able-to-fail parity test -> run `deslop gate` |
| **Refactor / deslop** | Read `/deletion-first-audit` & `/comment-and-prose-hygiene` | Delete dead tests/wrappers/theater -> extract cohesive modules -> verify module boundaries with `deslop-please` (if installed, optional external module-hygiene binary) and `deslop check --strict` |
| **Wiring audit** | Run `deslop check --lang wire --strict` | Trace HTTP and WebSocket (WS) dispatch, emitted vs. subscribed events, and schema-to-handler parity end-to-end |
| **Formal verification** | Run `/formal-verification` | Build finite-state or invariant model -> prove it catches an injected break -> record covered files & sync commit SHA |
| **Pre-PR ship** | Compare receipts with `deslop inspect --diff <base-receipt.json> <head-receipt.json>` | Commit clean tree -> run `deslop selftest` + `deslop gate --phase post-build --strict --receipt .deslop/receipt.json` -> verify `CLEAN (UNTAINTED)` -> run `/copy-clarity-review` |

## Harness Adapter Reference

| Concept | Antigravity | Claude Code | Codex | Cursor |
|---|---|---|---|---|
| Plugin manifest | Root `plugin.json` | `.claude-plugin/plugin.json` | N/A | `.cursor-plugin/plugin.json` |
| Require explicit user invocation (prevent auto-triggering) | `disable-model-invocation: true` | `disable-model-invocation: true` | `agents/openai.yaml` (`allow_implicit_invocation: false`) | `disable-model-invocation: true` |
| Subagent invocation | `invoke_subagent` (omit Cursor-specific `model:` frontmatter fields) | `Agent` tool (`model` + `effort`) | `spawn_agent` with verbatim agent instructions | `Task` tool |
