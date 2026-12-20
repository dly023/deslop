# Core Engineering Principles

These principles govern every code change, architecture decision, and review in repositories managed by `deslop`.

## 1. Contract-First Single Source of Truth
- Define shared schemas, enums, and Remote Procedure Call (RPC) contracts once in typed code (one shared contract/protocol module or crate).
- Destructure wire Data-Transfer Objects (DTOs) exhaustively without wildcards (`..`) so adding a field forces compile-time updates across producers and consumers.
- Never duplicate config defaults, endpoint lists, domain status vocabularies, or raw string-keyed JSON scraping across frontend and backend handlers.
- Golden cross-language wire contract fixtures MUST be bidirectional and non-empty: capture real RPC replies on seeded non-empty records (including nested object arrays), accepted write request payloads, real captured WebSocket/SSE push frames, and a `domain_vocab` block generated directly from backend enums. Empty-DB fixtures hide decode crashes.
- When Rust and Go share a `config.toml` file, preserve foreign config tables verbatim (`Option<toml::Table>`) so one runtime's `Config::save()` never wipes the other's sections.

## 2. Minimalism and Low Process Count
- Prefer deleting unused code, redundant wrappers, and extra knobs over adding new abstractions or background processes.
- Keep settings strictly minimal; omit toggles unless a real operational scenario requires runtime switching.
- Apply **deletion-first** cleanup before introducing helper layers.

## 3. End-to-End Wiring Closure and Honest Verification
- Trace every data or control edge from producer through storage/transport to consumer—unit tests on isolated pieces do not prove wiring.
- Missing optional tools must report `DEGRADED` and taint the verification receipt, never silently report `PASS`.
- Every guardrail, check, and formal property must be proven **Able to fail**: demonstrate it fails loudly on a real broken variant before trusting a pass.
- In Rust + Go native UI monorepos, enforce package DAG boundaries via nested `.go-arch-lint.yml`, assert Desktop/Mobile build-tag stub parity via unbuild-tagged interface contracts (`var _ PaneContract = (*Pane)(nil)`) + AST tests plus full-module `go vet -tags ios ./...` checks, keep reactive UI keys strongly typed (struct keys + monotonic revision counters, never `fmt.Sprintf("%d:%d", len(a), len(b))`), and verify SQLite/Postgres schema parity statically in unit tests.
- Never allow background `go func()` callbacks in Go UI stores/sources to mutate reactive signals directly; always marshal UI state writes through `PostUI(...)` and guard the rule with a `go/ast` invariant test.
- Guardrail scripts that strip `#[cfg(test)]` sections from Rust files must count brace balance and only skip the `#[cfg(test)]` item—never truncate scanning at the first `#[cfg(test)]` line (which blinds production code placed after inline test helpers).

## 4. Fail-Closed Security and Bounded Resources
- Database, auth, and config read errors must fail closed (reject or abort instead of falling back to permissive defaults like `open_execution_policy`).
- Replace UTF-8 byte-index string slicing (`&s[..n]`) in Rust with char-boundary-safe helpers (`floor_char_boundary`, `get`, `chars`, `strip_prefix`), confine workspace paths via deepest-existing-ancestor `canonicalize` / `EvalSymlinks` (including missing target children), and enforce outbound HTTP SSRF checks (blocking loopback/private/metadata IPs on initial connect and every redirect).
- Persist secrets and config atomically via sibling temp-file write, sync, and rename—never truncate-and-write in place. Persist paired CAS state transitions + idempotency receipts inside a **single** transaction (`TransactionBehavior::Immediate` in SQLite), never split across separate transactions where a crash or cancel can leave partial truth.
- Advance watermark/read cursors *before* awaiting or emitting pre-cancel notifications so interrupted or raced operations never replay stale tails. Separate retryable transient errors from deterministic terminal failures in single-flight replay caches.
- Single-daemon data directories must hold an OS advisory lock (`flock`) across the whole Core lifetime and guard owner-privileged runtime mutations with an ephemeral startup token rather than trusting any localhost caller or static config secret.
- Bound every subprocess pipe (`wait_with_output` or dual drains), subprocess deadline (`exec.CommandContext` with timeout), HTTP client timeout (`&http.Client{Timeout: ...}`, `reqwest::Client::builder().timeout(...)`), HTTP body/decompressor read (`io.LimitReader` / `to_bytes(..., MAX)` / `.take(limit)`), and queue depth. Never run synchronous subprocess or network I/O on a UI main thread.
- Package release tarballs on macOS with `COPYFILE_DISABLE=1` (`--no-mac-metadata`) so AppleDouble `._*` sidecar entries never leak into Linux/Windows distributions.
- Keep RAII `Drop` guards free of heavy service back-references (`Arc<AsyncRwLock<State>>` or narrow watch/cancel handles instead of `Arc<Service>`) so submodules remain acyclic and zero-tangle.
- Keep reactive UI render bodies pure: never write UI signals (`.Set`/`.Update`) directly inside render functions or background goroutines; marshal worker updates through `PostUI(...)`/`postUI(...)`.

## 5. Cross-Platform Readiness
- Support macOS (Apple Silicon), headless Linux servers, and Windows remote workflows cleanly without assuming interactive GUI browsers on remote hosts.

## 6. Self-Explanatory Copy
- Every CLI `--help` page, error message, diagnostic (`What` / `Why` / `Fix`), receipt summary, and skill guide must be self-explanatory on first read.
- Never force users or agents to grep source code to understand what failed, why it matters, or which exact command fixes it.
- Verify copy clarity with a fresh third-party reviewer who did not write the code.

## 7. Encode First, Delete Prose
- Whenever a review rule or bug pattern can be checked statically or by tests, encode it as a `deslop` rule or compiler lint, prove it fails on bad code, and delete duplicate documentation prose.

## 8. Two-Layer Architecture: Abstract Contracts, Not Processes
- **Layer 1 — Hard core (abstract early, keep narrow)**: Only four kinds of boundary earn an early shared abstraction:
  1. **Contracts & data shapes** — what crosses a boundary, never how it is produced (`core-contract` types, the `LanguagePack` trait, persisted receipt/waiver JSON). Keep contracts narrow: a trait that dictates call order or a growing `mode` enum is a process in disguise.
  2. **Stateless primitives** — deterministic, business-free transforms (`core_contract::hash`, `core_contract::time`); prefer a vetted crate over a hand-rolled one (§9).
  3. **Thin I/O shells** — one adapter per uncontrolled outside world (`core-io` for files and subprocesses), shaped by what callers need, never a universal gateway. Use dependency injection only at real external boundaries (DB, filesystem, network, clock, model runtime, env); never pass `Deps` / `Dependencies` parameter bags into pure internal helpers or sibling functions.
  4. **Global invariants** — rules where one missed copy is an incident (rule catalogs, receipt taint logic, `RepoConfig` validation): one source of truth, locked into enums/newtypes and Able-to-fail tests so illegal states are unrepresentable.
- **Layer 2 — Disposable leaves (never abstract processes)**: Commands, rule implementations, per-language scanners, workflows, and UI stay flat and independent. Do not extract shared business flows, "universal" forms or pipelines, or helpers steered by `bool`/`mode` flags—duplication is cheaper than the wrong abstraction. Refactor only when blocked on the current change (*make the change easy, then make the easy change*), never neighbors you did not touch.
- **Co-change test**: Before extracting two similar pieces, ask *"When requirements shift in six months, must these change together, or will they likely diverge?"* Must change together → extract (true duplication). Likely to diverge → keep the duplication (coincidental similarity).

## 9. Dependencies by Evidence
- Adopt external crates only when benchmarked performance, spec-compliant parsing, or correctness wins outweigh build cost—never out of habit and never as a zero-dependency dogma that produces brittle hand-rolled parsers.
- Audit every dependency for permissive licensing and advisories (`cargo-deny`), keep heavy parsers isolated in leaf `pack-*` crates away from low fan-in cores, and keep workspace source `unsafe_code = "forbid"`.
- When adapting an algorithm, rule, or config from an external OSS repository, add a nearby `// NOTICE:` permalink pinned to the exact commit SHA and line range (`#L<start>-L<end>`), never a floating branch URL.

## 10. Open-World Data Over Closed Identity
- Before introducing any string literal, `match`/`switch` arm, fallback default, or UI tab/chip list, pass the **3-Question Open-World Gate**:
  1. **Capability, not identity**: Does dispatch, authorization, or UI mounting branch on *who* an entity is (`id == "scholar"`, `id == "ops-gateway"`, `node == "amd"`) instead of *what capability or config* it carries (`opt_in_tools`, `access_level`, `inspector`)? Seed defaults belong in one declarative blueprint table; runtime code must stay identity-blind.
  2. **Live catalog, not closed preset**: Could a user create a new category, model provider, node name, or agent handle tomorrow? Derive filter chips, form options, and default pickers dynamically from live persisted or discovered catalogs, and respect explicit user un-equip/empty overrides (`"none"` / `[]`) instead of letting seed presets re-impose defaults.
  3. **Equipable widget library, not hard-bound view**: Package domain-specialized UI panels (special-ops decks, inspectors, quick actions) as an open widget catalog keyed by capability spec ID + user-configurable settings binding, never hard-wired to a single entity name.
- Encode this gate statically in `deslop.toml` `[[custom_rules]]` (`forbid_any` + `exclude_globs`) and AST invariant tests banning domain identity literals outside the single seed/vocabulary module.
