# Core Engineering Principles

These principles govern every code change, architecture decision, and review in repositories managed by `deslop`.

## 1. Contract-First Single Source of Truth
- Define shared schemas, enums, and Remote Procedure Call (RPC) contracts once in typed code (one shared contract/protocol module or crate).
- Destructure wire Data-Transfer Objects (DTOs) exhaustively without wildcards (`..`) so adding a field forces compile-time updates across producers and consumers.
- Never duplicate config defaults, endpoint lists, or raw string-keyed JSON scraping across frontend and backend handlers.

## 2. Minimalism and Low Process Count
- Prefer deleting unused code, redundant wrappers, and extra knobs over adding new abstractions or background processes.
- Keep settings strictly minimal; omit toggles unless a real operational scenario requires runtime switching.
- Apply **deletion-first** cleanup before introducing helper layers.

## 3. End-to-End Wiring Closure and Honest Verification
- Trace every data or control edge from producer through storage/transport to consumer—unit tests on isolated pieces do not prove wiring.
- Missing optional tools must report `DEGRADED` and taint the verification receipt, never silently report `PASS`.
- Every guardrail, check, and formal property must be proven **Able to fail**: demonstrate it fails loudly on a real broken variant before trusting a pass.

## 4. Fail-Closed Security and Bounded Resources
- Database, auth, and config read errors must fail closed (reject or abort instead of falling back to permissive defaults).
- Persist secrets and config atomically via sibling temp-file write, sync, and rename—never truncate-and-write in place.
- Bound every subprocess pipe (`wait_with_output` or dual drains), decompressor read (`.take(limit)`), queue depth, and HTTP/subprocess timeout.

## 5. Cross-Platform Readiness
- Support macOS (Apple Silicon), headless Linux servers, and Windows remote workflows cleanly without assuming interactive GUI browsers on remote hosts.

## 6. Self-Explanatory Copy
- Every CLI `--help` page, error message, diagnostic (`What` / `Why` / `Fix`), receipt summary, and skill guide must be self-explanatory on first read.
- Never force users or agents to grep source code to understand what failed, why it matters, or which exact command fixes it.
- Verify copy clarity with a fresh third-party reviewer who did not write the code.

## 7. Encode First, Delete Prose
- Whenever a review rule or bug pattern can be checked statically or by tests, encode it as a `deslop` rule or compiler lint, prove it fails on bad code, and delete duplicate documentation prose.

## 8. Two-Layer Architecture (Hard Core Contracts, Disposable Leaves)
- **Layer 1 — Core data structures & module boundaries**: Slow down here; lock invariants into explicit enums/newtypes (`RustFeatureSelection`), single-source renderers, and strict one-way dependencies so illegal states are unrepresentable.
- **Layer 2 — Business logic, commands & UI leaves**: Keep leaf modules flat, isolated, and disposable. Prefer honest local duplication over premature shared abstractions, and refactor only when blocked on the current change (*make the change easy, then make the easy change*) without touching unrelated neighbors.

## 9. Dependencies by Evidence
- Adopt external crates only when benchmarked performance, spec-compliant parsing, or correctness wins outweigh build cost—never out of habit and never as a zero-dependency dogma that produces brittle hand-rolled parsers.
- Audit every dependency for permissive licensing and advisories (`cargo-deny`), keep heavy parsers isolated in leaf `pack-*` crates away from low fan-in cores, and keep workspace source `unsafe_code = "forbid"`.
