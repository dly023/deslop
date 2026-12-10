---
name: setup-deslop
description: Set up and run the deslop code-quality and verification-honesty harness on a Rust, Go, or TypeScript repository.
---

# Setup `deslop`

Run these steps in order when onboarding or verifying a repository:

1. **Check local tools and environment conflicts**:
   ```bash
   deslop doctor
   ```
   Fix any `[BLOCKING]` items (for example missing compilers or conflicting `RUSTC_WRAPPER` settings) before trusting build timing or caches.

2. **Preview and initialize starter guardrails**:
   ```bash
   deslop init          # dry-run preview (no files modified)
   deslop init --apply  # write starter configs and hooks atomically
   ```

3. **Run fast static checks (zero AI, < 500ms)**:
   ```bash
   deslop check --strict
   ```
   Fix every reported `What` / `Why` / `Fix` item. Only add a waiver (`deslop waive <RULE_ID> --reason "<concrete invariant >= 12 chars>"`) when an exception is genuinely unavoidable.

4. **Run the full build gate and verify an honest receipt**:
   ```bash
   deslop gate --phase post-build --strict --receipt .deslop/receipt.json
   # Re-read a previously saved receipt later:
   deslop inspect .deslop/receipt.json
   ```
   Verify `Receipt Verdict` reads `CLEAN (UNTAINTED ...)`.
