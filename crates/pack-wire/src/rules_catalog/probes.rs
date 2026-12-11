//! Single-source planted broken/clean probes driving both `able_to_fail` and `deslop selftest`.

use core_contract::types::RuleProbe;

const WIRE_CONFIG: &str = "wire_dto_types = [\"SessionEvent\"]\nwire_client_dirs = [\"web/api\"]\n";

const WIRE_BAD: &[(&str, &str)] = &[
    ("deslop.toml", WIRE_CONFIG),
    (
        "backend/src/handler.rs",
        concat!(
            "fn handle(ev: SessionEvent, v: &Value) {\n",
            "  let SessionEvent { id, .. } = ev;\n",
            "  let _a = v.get(\"a\").and_then(|x| x.as_str());\n",
            "  let _b = v.get(\"b\").and_then(|x| x.as_str());\n",
            "  let _c = v.get(\"c\").and_then(|x| x.as_str());\n",
            "  emit_event(\"turn_started\");\n",
            "}\n",
        ),
    ),
    (
        "web/ui/panel.ts",
        concat!(
            "fetch(\"/api/turns\");\n",
            "source.addEventListener(\"turn_finished\", () => {});\n",
        ),
    ),
];

const WIRE_GOOD: &[(&str, &str)] = &[
    ("deslop.toml", WIRE_CONFIG),
    (
        "backend/src/handler.rs",
        concat!(
            "fn handle(ev: SessionEvent, req: TypedReq) {\n",
            "  let SessionEvent { id, seq } = ev;\n",
            "  emit_event(\"turn_finished\");\n",
            "}\n",
        ),
    ),
    (
        "web/api/client.ts",
        "export function getTurns() { return fetch(\"/api/turns\"); }\n",
    ),
    (
        "web/ui/panel.ts",
        concat!(
            "source.addEventListener(\"turn_finished\", () => {});\n",
            "window.addEventListener(\"keydown\", () => {});\n",
        ),
    ),
];

/// Able-to-fail probes covering all 4 cross-language `WIRE_*` rules.
pub const WIRE_PROBES: &[RuleProbe] = &[
    RuleProbe {
        rule_id: "WIRE_EXHAUSTIVE_DESTRUCTURE",
        bad_files: WIRE_BAD,
        good_files: WIRE_GOOD,
    },
    RuleProbe {
        rule_id: "WIRE_STRINGLY_JSON_SCRAPE",
        bad_files: WIRE_BAD,
        good_files: WIRE_GOOD,
    },
    RuleProbe {
        rule_id: "WIRE_RAW_RPC_CALL",
        bad_files: WIRE_BAD,
        good_files: WIRE_GOOD,
    },
    RuleProbe {
        rule_id: "WIRE_ORPHAN_EVENT_TOPIC",
        bad_files: WIRE_BAD,
        good_files: WIRE_GOOD,
    },
];
