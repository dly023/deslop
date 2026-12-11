---
name: formal-verification
description: Create or update formal/exhaustive verification models that stay faithful to real code and are proven Able to fail.
disable-model-invocation: true
---

# Formal Verification Standard

A model or invariant check that you have never seen fail proves nothing. Apply these 7 rules whenever building or updating formal/exhaustive state checks:

1. **True to the code**: Map every state variable and atomic transition 1-to-1 to real code paths and identifiers.
2. **Able to fail**: Temporarily remove a guard or reorder a step in real code (or a scratch copy), run the model/check, verify it fails loudly with a clear failing trace (counterexample), then revert the scratch break.
3. **Findings stay findings**: Never weaken a property or add assumptions just to turn a failing check green; fix the code or report the counterexample clearly.
4. **Honest about scope**: State bounded exploration depths, concurrency assumptions, and excluded failure modes explicitly.
5. **Readable without the tool**: Write each invariant in one plain sentence plus one sentence describing the real bug it prevents.
6. **Cheap to rerun**: Pin one reproducible command so every relevant edit can re-verify cleanly.
7. **Sync commit upkeep**: Record the exact covered files and git commit hash (sync commit SHA) where fidelity was last confirmed; whenever covered files change, update the model from code first and re-prove **Able to fail**.

## When to use Kani (`#[kani::proof]`)

- **Ideal targets**: `unsafe` pointer/FFI boundaries, fixed-width arithmetic overflow/shift invariants, zero-copy codecs/parsers, and finite state machines (when present, `deslop gate --phase pre-pr` runs `cargo kani --workspace` as `rust_kani` at tier `D2`).
- **Poor fit**: String/AST/filesystem-heavy application crates — prefer fast unit/integration tests plus `cargo mutants` over symbolic SMT proof harnesses.
