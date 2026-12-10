---
name: blast-radius
description: Verify cross-boundary safety by climbing to an executed failing proof instead of guessing from grep results.
disable-model-invocation: true
---

# Blast-Radius Proof Ladder

Never declare a cross-module or cross-language change "safe" by intuition. Climb to at least rung 4 before merging:

1. **Asserted** *(worthless)*: "Looks fine."
2. **Cited**: Named exact `file:line` definitions and callers.
3. **Traced step-by-step**: Walked error propagation, drop order, lock lifetimes, and wire serialization paths across language boundaries.
4. **Executed failure proof** *(minimum bar)*: Ran a real script or test proving the failure triggers without the fix and passes with it.
5. **End-to-end verified**: Exercised cleanly through the built application binary or live host process.

Always check where `grep` stops: indirect traits/interfaces, async drop/teardown timing, serialized JSON/YAML/SQL formats, and cross-language readers (`Rust <-> TypeScript` or `Go`).
