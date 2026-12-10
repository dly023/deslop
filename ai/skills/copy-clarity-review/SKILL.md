---
name: copy-clarity-review
description: Run a blinded third-party review of all CLI help, errors, diagnostics, receipts, and docs for self-explanatory clarity.
disable-model-invocation: true
---

# Copy Clarity Review Workflow

Use this workflow after modifying user-facing messages, CLI help text, diagnostic rules, receipt rendering, or documentation:

1. **Generate the complete copy review packet** (single source of truth straight from compiled code):
   ```bash
   deslop ai review-copy > deslop-copy-packet.md   # save outside git, e.g. /tmp/deslop-copy-packet.md on macOS/Linux
   ```
2. **Spawn an independent third-party subagent**:
   - Launch a fresh subagent using the instructions in `agents/copy-clarity-reviewer.md`.
   - Pass **only** the packet content—do NOT include author defense, design rationale, or leading hints.
3. **Fix every genuine clarity gap**:
   - Rewrite any unclear acronym, missing next-step command, or vague summary directly at its source.
   - Re-run `cargo test --workspace` and re-sync generated harness files (`deslop ai sync && deslop ai sync --check`) before committing.
