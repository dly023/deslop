# Blinded A/B Evaluation Rubric

Use this protocol whenever testing whether a skill, prompt, or rule change improves real engineering outcomes without fooling yourself.

## Non-Negotiable Blinding Rules
1. **No meta-words in candidate inputs**: Never include `eval`, `test`, `judge`, `experiment`, `rubric`, `score`, `compare`, `benchmark`, `candidate`, or `arena` in candidate prompts, temp directories, or filenames.
2. **Organic prompts only**: Prompt candidates like normal engineering requests stating the task goal only—never ask which skill or rule file they followed.
3. **Isolated workspaces**: Place each variant in a clean temp repository with no sibling variants or git history leaks.
4. **Order-swapped cross-vendor judging**: Have an independent judge score sanitized variant labels (`Variant Alpha` / `Variant Beta`) in both presentation orders (`A` then `B`, and `B` then `A`) to cancel position bias. Treat order-sensitive flips as ties.
5. **Audit transcripts**: Verify the with-change variant (treatment) actually opened the skill/rule files under test, and the unchanged baseline (control) had zero accidental exposure (contamination).
6. **Pre-register pass/fail criteria before running**: Freeze objective checks plus subjective rubric criteria before seeing outputs; prune any skill prose that fails to improve outcomes over minimal baselines.
