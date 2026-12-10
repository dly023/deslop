---
name: deletion-first-audit
description: Remove AI-generated bloat, verification theater, redundant tests, and speculative fallbacks before adding abstractions.
disable-model-invocation: true
---

# Deletion-First Audit

Inspect and simplify in strict priority order:

1. **Test-suite bloat**: Delete duplicate equivalence-class permutations, mock-verifies-mock tests, and weak assertions already dominated by stronger end-to-end checks. Keep one clear failing-capable integration test per real boundary.
2. **Verification theater** (apply the 6-point Independence Test—Producer, Verifier, Independent knowledge, Independent authority, Independent failure domain, Action):
   - Delete self-issued checksums, `evidence.json` ledgers checked only by the same process, double-execution recomputes, or `"Validated"` wrappers without a real trust boundary.
3. **Defensive and fallback bloat**: Inside trusted internal code, delete silent fallbacks (`try new; catch: old`) and broad catch-and-default handlers so real bugs surface loudly. Preserve fail-closed security, auth, transaction, concurrency, and external protocol boundaries.
4. **Closed justification loops**: When a test, validator, helper, and config exist only to justify one another with no external caller or contract, delete the entire cluster together.

## Confidence Gate
- **HIGH confidence** (zero callers outside cluster, redundant/tautological): delete directly.
- **MEDIUM confidence** (unclear historical compatibility or external callers): stop and verify before deleting.
- **LOW / security-critical** (auth, locks, transactions, file atomicity): preserve and strengthen.
