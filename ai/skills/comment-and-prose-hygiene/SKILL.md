---
name: comment-and-prose-hygiene
description: Prune narrating comments and bloated agent prose after encoding enforceable rules statically.
disable-model-invocation: true
---

# Comment and Prose Hygiene

## Five Allowed Comment Exceptions
Delete comments that restate what syntax or naming already shows. Keep comments ONLY when they state:
1. Legal or license headers required by repository policy.
2. Non-obvious invariants forced by an external dependency, OS kernel, compiler, or hardware protocol (for example SQLite write-ahead logging (WAL) `BEGIN IMMEDIATE` or macOS `/tmp` symlink behavior).
3. Justified lint suppressions naming an exact lint rule and `>= 12`-char concrete reason (never broad `#[allow(warnings)]` or bare `@ts-ignore`).
4. Public API contract doc comments (`///` / `//!`) explaining non-obvious behavior and error conditions.
5. Issue, protocol specification (RFC), or commit-pinned external OSS attribution links (`// NOTICE:` using an immutable commit SHA + `#L<start>-L<end>`, never a floating `main` URL) explaining constraints or provenance code alone cannot express.

## Prose Pruning Rule
Whenever an instruction in `AGENTS.md`, `docs/`, or skills can be enforced mechanically:
1. Implement it as a `deslop` static rule or compiler check.
2. Prove the new check fails on a broken fixture (**Able to fail**).
3. Delete the duplicate prose instructions so agents carry minimum prompt noise.
