---
name: setup-deslop
description: Set up and run the deslop code-quality and verification-honesty harness on a Rust, Go, or TypeScript repository.
---

# Setup `deslop`

Run these steps in order when onboarding or verifying a repository:

1. **Check local tools, worktree caches, and environment conflicts**:
   ```bash
   deslop doctor
   ```
   Fix any `[BLOCKING]` items (missing compilers, missing `RUSTC_WRAPPER` binary, or conflicting `RUSTC_WRAPPER` settings). In multi-worktree agent workflows, keep per-worktree `target/` directories and prefer `kache` to reuse compiled artifacts safely via copy-on-write clones.

2. **Preview and initialize starter guardrails**:
   ```bash
   deslop init          # dry-run preview (no files modified)
   deslop init --apply  # write starter configs, Rust lints template, and hooks atomically
   deslop ai crate-context --write  # generate offline edition/MSRV/dependency guidance
   ```

3. **Run fast static checks (zero AI, < 500ms)**:
   ```bash
   deslop check --strict
   ```
   Fix every reported `What` / `Why` / `Fix` item. Only a human operator may record an unavoidable waiver in the CLI (`deslop waive <RULE_ID> --reason "<concrete invariant >= 12 chars>"`; MCP refuses agent-issued waivers).

4. **Run the full build gate, selftest, and verify an honest receipt**:
   ```bash
   deslop selftest
   deslop gate --phase post-build --strict --receipt .deslop/receipt.json
   # Re-read a previously saved receipt later:
   deslop inspect .deslop/receipt.json
   ```
   Verify `Receipt Verdict` reads `CLEAN (UNTAINTED ...)`.

5. **Register the MCP server with your coding agent (optional)**:
   ```bash
   deslop mcp print --client all
   deslop mcp install --provider all --dry-run
   ```
