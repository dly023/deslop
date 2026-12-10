---
name: rust-metacognition
description: Reason across Domain, Design, and Mechanics layers before writing or fixing Rust code, and ground dependency usage with offline crate context.
---

# Rust Meta-Cognition & Grounded Design

Do not patch compiler errors mechanically with `.clone()`, `Arc<Mutex<_>>`, or `#[allow(...)]`. Trace up from the compiler diagnostic to the design and domain invariants first.

## 1. Ground Dependencies Before Writing Code

1. Run `deslop ai crate-context` (or `deslop_crate_context` MCP) to read the repository's **edition**, **MSRV**, **library vs. binary** crate roles, resolved dependency versions, and active framework exemptions (e.g., `bevy::prelude::*`, Tokio async lock rules, SQLite `BEGIN IMMEDIATE`).
2. Inspect exact public APIs and `[features]` offline with `deslop ai crate-context --crate <name>` (or `deslop_crate_context` with `crate_name`) and `deslop deps` before editing `Cargo.toml` or writing integration code.
3. Never guess crate APIs, feature flags, or versions from memory; verify them directly against local `$CARGO_HOME/registry/src`, `rust-analyzer`, or crates.io.

## 2. Three-Layer Cognitive Trace

- **Layer 3 — Domain Constraints (WHY)**: Who owns this entity's lifecycle? Is this audit/immutable data, a unique resource, or request-scoped state? What invalid states must be unrepresentable at compile time?
- **Layer 2 — Design Choices (WHAT)**: Choose owned values vs. borrowed views (`&str`, `&[T]`), `Arc<T>` for shared immutable snapshots, data-carrying enums instead of `bool` flags, and typed `thiserror` error enums in libraries.
- **Layer 1 — Language Mechanics (HOW)**: Only after Layers 3 and 2 are clear should you pick `&T`, `&mut T`, `Cow<'_, str>`, lifetimes, or `#[expect(lint, reason = "...")]`.

## 3. Borrow-Checker Rescue Ladder (Never `.clone()` First)

When facing `E0382`, `E0499`, `E0502`, or `E0597`, try these in order before cloning:
1. Shorten the borrow scope with a named `let` or tight `{ ... }` block (especially before `.await`).
2. Split chained method calls into typed intermediate bindings so disjoint borrows are visible.
3. Move out of `&mut self` with `std::mem::take`, `std::mem::replace`, or `Option::take`.
4. Split large structs into cohesive sub-structs so fields can be borrowed independently across methods.
5. Share immutable domain records with `Arc<T>` (`Arc::clone(&x)`) or indices into an owning `Vec`.
6. Only clone small/cheap data deliberately—never add `.clone()` solely to silence the borrow checker (`RUST_CLONE_DENSITY` flags >= 8 clones/file).

## 4. Anti-Pattern Root-Cause Table

| Symptom | Hidden Design Problem | Architectural Fix |
|---|---|---|
| `.clone()` everywhere | Unclear data ownership | Borrow `&str`/`&[T]`, `mem::take`, or `Arc<T>` snapshot |
| `.unwrap()` / `.expect()` | Unmodeled failure path | Return `Result<T, DomainError>` and propagate with `?` |
| `bool` params (`save(true)`) | Unreadable call-site mode | Two-variant enum (`SaveMode::Apply`) or separate methods |
| `#[allow(...)]` or `#![deny(warnings)]` | Suppressed or brittle lint policy | Fix root cause, or `#[expect(lint, reason = "...")]`; use `-D warnings` in CI |
| `Mutex::lock().unwrap_or_else(\|e\| e.into_inner())` | Masked panic / torn state | Propagate lock failure or rebuild consistent state cleanly |
