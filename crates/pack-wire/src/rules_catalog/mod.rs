//! Canonical catalog of all 4 cross-language wire contract D0 rules.

mod probes;
pub use probes::WIRE_PROBES;

use core_contract::types::{Lang, Layer, RuleSpec, Severity};

/// All 4 `WIRE_*` cross-boundary contract parity rules.
pub const WIRE_RULES: &[RuleSpec] = &[
    RuleSpec {
        id: "WIRE_EXHAUSTIVE_DESTRUCTURE",
        lang: Lang::CrossWire,
        layer: Layer::StaticD0,
        default_severity: Severity::Error,
        summary: "Protocol data-transfer object (DTO) struct destructuring uses wildcard `..`, silently dropping fields across layers.",
        why: "When a protocol message gains a field, `..` ignores it without a compiler error, causing mismatched defaults between producer and consumer.",
        fix: "Destructure every field of DTO types listed in `wire_dto_types` in `deslop.toml` explicitly without `..`.",
    },
    RuleSpec {
        id: "WIRE_STRINGLY_JSON_SCRAPE",
        lang: Lang::CrossWire,
        layer: Layer::StaticD0,
        default_severity: Severity::Warning,
        summary: "Application handler scrapes dynamic JSON via repeated `.get(\"key\").and_then(...)` lookups instead of typed schemas.",
        why: "Raw string-keyed JSON extraction bypasses compile-time protocol parity and hides renamed or missing fields.",
        fix: "Decode wire payloads into a shared typed contract struct rather than poking raw string keys repeatedly.",
    },
    RuleSpec {
        id: "WIRE_RAW_RPC_CALL",
        lang: Lang::CrossWire,
        layer: Layer::StaticD0,
        default_severity: Severity::Error,
        summary: "Frontend code calls `fetch(\"/api/...\")` outside the configured typed transport client directory.",
        why: "Ad-hoc `fetch` calls bypass shared request/response types, auth headers, and error normalization.",
        fix: "Route backend API calls through your typed client module inside a directory listed in `wire_client_dirs` in `deslop.toml`.",
    },
    RuleSpec {
        id: "WIRE_ORPHAN_EVENT_TOPIC",
        lang: Lang::CrossWire,
        layer: Layer::StaticD0,
        default_severity: Severity::Warning,
        summary: "Frontend subscribes to a custom backend event topic that is never emitted in backend code.",
        why: "Dead or renamed event subscriptions leave UI panels silently stale with no runtime or compiler error.",
        fix: "Verify the exact topic name matches the backend emitter, or remove the stale listener.",
    },
];

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn all_wire_rules_have_unique_ids_and_self_explanatory_copy() {
        assert_eq!(WIRE_RULES.len(), 4);
        let mut seen = BTreeSet::new();
        for rule in WIRE_RULES {
            assert!(seen.insert(rule.id), "duplicate rule id: {}", rule.id);
            assert_eq!(rule.lang, Lang::CrossWire);
            assert!(rule.summary.len() >= 16, "short summary: {}", rule.id);
            assert!(rule.why.len() >= 16, "short why: {}", rule.id);
            assert!(rule.fix.len() >= 16, "short fix: {}", rule.id);
        }
    }
}
