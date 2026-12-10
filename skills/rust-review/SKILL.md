---
name: rust-review
description: Audit Rust code by priority (Soundness, Errors, API Design, Idioms, Docs/Tests) with concrete rule citations and minimal fixes.
disable-model-invocation: true
---

# Rust Code Review Standard

Produce a prioritized, actionable review report without rewriting unrelated code. Cite `file:line`, the rule violated, why it matters, and the smallest fix.

## 1. Establish Scope & Context First

1. Run `deslop ai crate-context` to determine **edition**, **MSRV**, **library vs. application** status, and framework exemptions (for example, Bevy systems take `Res<T>`/`Query` by value and use `bevy::prelude::*`).
2. State clearly at the top whether the target is held to **Library** rules (strict public API, concrete error enums, `# Errors` / `# Panics` / `# Safety` docs) or **Application** rules (simplicity, concrete types, `anyhow`-style context).

## 2. Run Deterministic Checks Before Manual Audit

Run the local checks first so mechanical issues are caught automatically:
```bash
deslop check --strict
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

## 3. Five-Tier Priority Audit

1. **Correctness & Soundness (`Must fix`)**:
   - Undocumented `unsafe` (`// SAFETY:`), `mem::transmute`, unsound safe wrappers, `mem::forget` leaks.
   - Reachable `unwrap()` / `expect()` / `panic!()` / `Drop` panics / unchecked indexing / truncating `as` casts.
   - `MutexGuard` held across `.await`, blocking I/O in `async fn`, poisoned locks recovered via `.into_inner()`.
   - Custom `Ord` disagreeing with `PartialEq` / `Hash`; SQLite `DEFERRED` write transactions under WAL.
2. **Error Handling (`Must fix` / `Should fix`)**:
   - Library public APIs returning `String`, `()`, `Box<dyn Error>`, or `anyhow::Error` instead of a typed error enum implementing `Display` + `std::error::Error`.
   - Swallowed errors (`let _ = ...`), `map_err(|_| ...)` dropping context, or bare error strings lacking file/input details.
3. **API Design (`Should fix`, strict for libraries)**:
   - `&String` / `&Vec<T>` / `&Box<T>` parameters instead of `&str` / `&[T]` / `&T`.
   - Raw `bool` parameters instead of two-variant enums; `Rc`/`Arc`/`RefCell` leaked into public signatures.
   - Missing `Debug`, `Display`, `Default` alongside `new()`, `#[non_exhaustive]` on public cross-crate enums, or `#[must_use]` on pure functions.
   - Wrong abstraction boundaries: shared helpers or traits that encode a business process or call order (instead of a contract, stateless primitive, thin I/O shell, or global invariant), or helpers steered by `bool`/`mode` flags. Apply the co-change test from `ai/principles.md` §8: extract only code that must change together; keep coincidental duplication.
4. **Idioms & Clarity (`Consider`)**:
   - Gratuitous `.clone()`, non-prelude wildcard imports (`use foo::*;`), `HashMap` iteration order leaking into deterministic output or tests, `#![deny(warnings)]` in source, `#[allow]` used where `#[expect]` fits.
5. **Documentation & Tests (`Should fix` / `Consider`)**:
   - Public library items missing docs or `# Errors` / `# Panics` / `# Safety` sections; doc examples using `.unwrap()` instead of `?`; bare `#[ignore]` without a substantive reason; missing **Able to fail** tests.

## 4. Required Report Format

Group repeated occurrences into one finding, respect documented intent, and always include a **What's already good** section:

```markdown
# Rust Review: <target>
<Scope, library vs. application, edition/MSRV, and tools run.>

## Must fix
### 1. <Title> (`path/file.rs:line`)
**Rule:** <deslop rule ID, clippy lint, or API Guideline code>
**Problem:** <1-2 sentences explaining concrete failure mode>
**Fix:** <minimal diff>

## Should fix
## Consider
## What's already good
- <2-4 concrete strengths observed>
```
