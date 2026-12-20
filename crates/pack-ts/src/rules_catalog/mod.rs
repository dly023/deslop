//! Canonical catalog of all 11 TypeScript static D0 rules with self-explanatory descriptions.

mod probes;
pub use probes::TS_PROBES;

use core_contract::types::{Finding, Lang, Layer, RuleSpec, Severity};

/// All 11 TypeScript D0 static rules.
pub const TS_RULES: &[RuleSpec] = &[
    RuleSpec {
        id: "TS_EXPLICIT_ANY",
        lang: Lang::TypeScript,
        layer: Layer::StaticD0,
        default_severity: Severity::Error,
        summary: "Production TypeScript code uses `any` (`: any`, `as any`, or `<any>`), disabling static type checking.",
        why: "Every `any` acts as an infectious hole in the type system that silently passes runtime shape mismatches downstream.",
        fix: "Use `unknown` with runtime narrowing, a specific interface, or generics instead of `any`.",
    },
    RuleSpec {
        id: "TS_SUPPRESSION_NO_REASON",
        lang: Lang::TypeScript,
        layer: Layer::StaticD0,
        default_severity: Severity::Error,
        summary: "`@ts-ignore`, `@ts-nocheck`, `@ts-expect-error`, or `eslint-disable` has no concrete explanation.",
        why: "Unexplained suppressions let real compiler and linter failures rot unnoticed across refactors.",
        fix: "Fix the underlying error, or write `// @ts-expect-error -- <reason >= 12 chars>` or `// eslint-disable-next-line <rule> -- <reason >= 12 chars>`.",
    },
    RuleSpec {
        id: "TS_EMPTY_CATCH",
        lang: Lang::TypeScript,
        layer: Layer::StaticD0,
        default_severity: Severity::Error,
        summary: "`catch` block swallows an exception silently with an empty `{}` body.",
        why: "Empty `catch` blocks hide network failures, corrupt JSON payloads, and permission errors behind apparent success.",
        fix: "Log, rethrow with context, or explicitly return a typed error result.",
    },
    RuleSpec {
        id: "TS_HARDCODED_FALLBACK_SECRET",
        lang: Lang::TypeScript,
        layer: Layer::StaticD0,
        default_severity: Severity::Error,
        summary: "Environment secret/token lookup falls back to a hardcoded default string (`|| \"...\"` or `?? \"...\"`).",
        why: "If the environment variable is unset in production, the server silently authenticates or signs tokens using a publicly known fallback string.",
        fix: "Fail closed at startup when required secret environment variables are missing instead of providing a hardcoded fallback.",
    },
    RuleSpec {
        id: "TS_CONSOLE_IN_PROD",
        lang: Lang::TypeScript,
        layer: Layer::StaticD0,
        default_severity: Severity::Warning,
        summary: "Leftover `console.log` or `console.debug` statement in production TypeScript code.",
        why: "Ad-hoc console logs pollute structured server output, leak debug internals, and slow hot UI loops.",
        fix: "Remove temporary `console.log`/`console.debug` calls or route diagnostic events through your structured logger.",
    },
    RuleSpec {
        id: "TS_JSON_DEEP_CLONE",
        lang: Lang::TypeScript,
        layer: Layer::StaticD0,
        default_severity: Severity::Warning,
        summary: "Uses `JSON.parse(JSON.stringify(...))` as a cloning shortcut.",
        why: "JSON round-tripping corrupts `Date`, `Map`, `Set`, `undefined`, and `BigInt` values while wasting allocation and CPU.",
        fix: "Use built-in `structuredClone(value)` or construct explicit typed copies.",
    },
    RuleSpec {
        id: "TS_SORT_NO_COMPARATOR",
        lang: Lang::TypeScript,
        layer: Layer::StaticD0,
        default_severity: Severity::Warning,
        summary: "Calls `.sort()` without an explicit comparator function.",
        why: "JavaScript `Array.prototype.sort()` converts items to UTF-16 strings by default (`[10, 2].sort()` produces `[10, 2]`) and mutates the array in place.",
        fix: "Pass a comparator (`items.toSorted((a, b) => a - b)` or `items.slice().sort((a, b) => a - b)` on older runtimes).",
    },
    RuleSpec {
        id: "TS_ASYNC_NO_AWAIT",
        lang: Lang::TypeScript,
        layer: Layer::StaticD0,
        default_severity: Severity::Warning,
        summary: "`async` function contains zero `await` expressions.",
        why: "Unnecessary `async` wrappers turn synchronous errors into rejected promises and hide synchronous control flow.",
        fix: "Remove `async` if the function does no asynchronous work, or await the async operation cleanly.",
    },
    RuleSpec {
        id: "TS_VOIDED_PROMISE",
        lang: Lang::TypeScript,
        layer: Layer::StaticD0,
        default_severity: Severity::Warning,
        summary: "Uses `void someCall(...)` to fire-and-forget a call without `.catch(...)` error handling.",
        why: "Dropped promises cause unhandled rejections and silently abandon failed background work.",
        fix: "`await` the call or attach `.catch((err) => ...)` to record or handle failures explicitly.",
    },
    RuleSpec {
        id: "TS_TYPE_LAUNDERING",
        lang: Lang::TypeScript,
        layer: Layer::StaticD0,
        default_severity: Severity::Error,
        summary: "Uses double-cast type laundering (`as unknown as T` or `as any as T`) without a `// SAFETY:` justification.",
        why: "Double-casting coerces incompatible types cleanly past TypeScript while crashing at runtime on missing fields.",
        fix: "Validate with a type guard or schema decoder instead of casting, or add `// SAFETY: <reason >= 12 chars>` proving the invariant.",
    },
    RuleSpec {
        id: "TS_ARCH_BOUNDARY",
        lang: Lang::TypeScript,
        layer: Layer::StaticD0,
        default_severity: Severity::Error,
        summary: "TypeScript module imports a higher layer defined in `ts_layer_order` of `deslop.toml`.",
        why: "Upward imports across application layers introduce cycles and tangle core domain code with UI/framework shells.",
        fix: "Invert the dependency with callbacks/interfaces in the lower layer, or move shared types into a lower layer listed earlier in `ts_layer_order`.",
    },
    RuleSpec {
        id: "TS_REDUNDANT_CATCH",
        lang: Lang::TypeScript,
        layer: Layer::StaticD0,
        default_severity: Severity::Warning,
        summary: "`try / catch` block catches an error only to immediately rethrow the exact same binding without adding context or `finally` cleanup.",
        why: "Wrapping code in `try { ... } catch (e) { throw e; }` adds indentation noise and zero behavioral or diagnostic value.",
        fix: "Delete the redundant `try / catch` wrapper, or wrap the rethrown error with actionable context (`throw new Error(\"Failed ...\", { cause: err })`).",
    },
    RuleSpec {
        id: "TS_DUPLICATE_HELPER",
        lang: Lang::TypeScript,
        layer: Layer::StaticD0,
        default_severity: Severity::Warning,
        summary: "Non-trivial unexported helper duplicates another function in the same package after renaming local variables and parameters.",
        why: "Agents often re-implement existing private helpers under new names, splitting bug fixes and increasing maintenance overhead.",
        fix: "Reuse the existing helper (export it internally within the package if needed) instead of duplicating its body.",
    },
];

/// Builds a typed TypeScript finding using metadata from `TS_RULES`.
pub(crate) fn build_ts_finding(
    rule_id: &str,
    rel_path: &str,
    line: usize,
    snippet: &str,
) -> Finding {
    let spec = TS_RULES.iter().find(|r| r.id == rule_id);
    let (severity, what, why, fix) = match spec {
        Some(s) => (
            s.default_severity,
            s.summary.to_string(),
            s.why.to_string(),
            s.fix.to_string(),
        ),
        None => (
            Severity::Warning,
            format!("TypeScript static finding '{rule_id}'."),
            "Static verification flagged this pattern.".to_string(),
            "Refactor the flagged TypeScript expression cleanly.".to_string(),
        ),
    };
    Finding {
        rule_id: rule_id.to_string(),
        lang: Lang::TypeScript,
        layer: Layer::StaticD0,
        severity,
        file: rel_path.to_string(),
        line,
        what,
        why,
        fix,
        snippet: snippet.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn all_ts_rules_have_unique_ids_and_self_explanatory_copy() {
        assert_eq!(TS_RULES.len(), 13);
        let mut seen = BTreeSet::new();
        for rule in TS_RULES {
            assert!(seen.insert(rule.id), "duplicate rule id: {}", rule.id);
            assert_eq!(rule.lang, Lang::TypeScript);
            assert!(rule.summary.len() >= 16, "short summary: {}", rule.id);
            assert!(rule.why.len() >= 16, "short why: {}", rule.id);
            assert!(rule.fix.len() >= 16, "short fix: {}", rule.id);
        }
    }
}
