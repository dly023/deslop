---
name: rust-port
description: Port TypeScript, JavaScript, Python, Go, C, or C++ modules to idiomatic Rust with behavioral-parity verification, anti-cheat gates, and PORTING.md.
disable-model-invocation: true
---

# Idiomatic Rust Porting & Parity Gate

Port observable **behavior**, not line-by-line source-language syntax. A port is only done when recorded behavior matches AND `deslop gate --strict` passes with zero stubs or escape hatches.

## 1. Map Observable Behavior & Obligations First

1. Read the source code, existing tests, and callers. Inventory every exported function, CLI command/flag, HTTP/RPC route, env var, error mode, and side effect (files written, DB mutations, outbound HTTP/mail).
2. Capture quiet edge cases: result ordering, tie-breaking, empty/whitespace inputs, integer overflow boundaries, and intentional errors.
3. Separate **essential behavior** from **incidental source idioms** (manual `malloc`/`free`, out-params, `NULL`/`None`, global mutable state, duck typing). Do not silently "fix" documented source quirks without recording the user's decision.

## 2. Capture Behavioral Specs & Port Tests First

1. Record real inputs, outputs, stdout/stderr, exit codes, and error types from the original program (or port its existing test suite plus characterization tests first) before writing the Rust implementation.
2. When porting stateful CLIs or servers incrementally, place a Rust strangler-fig front door in front of the original and track fallback rate down to zero before removing the legacy runtime.

## 3. Design an Idiomatic Rust API

| Source Pattern | Idiomatic Rust Target |
|---|---|
| `NULL` / `None` / `undefined` | `Option<T>` |
| Error codes (`-1`), `errno`, exceptions, `(val, err)` | `Result<T, E>` with a concrete error enum (`Display` + `std::error::Error`) |
| Out-parameters (`int *out`) | Return struct or tuple |
| Bitmasks, flag ints, closed magic strings | Named options struct, `bitflags`, or typed `enum` with `FromStr`/`Display` |
| Ordered dict / JS object iteration order | `Vec` or `BTreeMap` when order is observable (never `HashMap` if order matters) |
| Global mutable state | Struct owned by caller |

- Do not reimplement the source runtime's exotic corner cases unless real workloads depend on them; document deliberate differences instead.
- Confine any required FFI `unsafe` to minimal audited shims with concrete `// SAFETY:` invariants.

## 4. Anti-Cheat Gate & `PORTING.md`

Before calling a port complete:
1. Verify zero remaining `todo!()`, `unimplemented!()`, `stub`, or hardcoded lookup tables of recorded answers.
2. Run `deslop check --strict`, `deslop gate --phase post-build --strict --receipt .deslop/receipt.json`, and `deslop selftest`.
3. Write `PORTING.md` next to the ported crate documenting:
   - **API mapping** (original symbol -> Rust symbol)
   - **Test & parity coverage** (original tests / recorded cases -> Rust tests)
   - **Deliberate differences** and **Preserved quirks**
   - **Verification receipt summary** (`CLEAN (UNTAINTED)`).
