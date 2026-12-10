//! JSON Schema definitions for MCP `tools/list`.

use std::collections::BTreeMap;

use core_contract::json::Value;

pub(crate) fn tool_definitions() -> Value {
    let specs = [
        (
            "deslop_doctor",
            "Check installed toolchains (Rust/Go/TS) and conflicting RUSTC_WRAPPER settings.",
            schema_cwd_only(),
        ),
        (
            "deslop_check",
            "Run sub-second deterministic static D0 checks across Rust, Go, TypeScript, and Wire contracts.",
            schema_check(),
        ),
        (
            "deslop_gate",
            "Run static D0 + compiler/linter D1 gate and optionally write a verification receipt.",
            schema_gate(),
        ),
        (
            "deslop_inspect",
            "Read a verification receipt or diff base vs. head receipts for regressions.",
            schema_inspect(),
        ),
        (
            "deslop_waive",
            "Record a justified rule exception in .deslop/waivers.json (rejects trivial placeholders).",
            schema_waive(),
        ),
        (
            "deslop_deps",
            "Analyze Cargo.lock for duplicate crate versions and native OpenSSL dependencies.",
            schema_cwd_only(),
        ),
        (
            "deslop_ai_sync",
            "Generate or drift-check Antigravity, Claude Code, Codex, and Cursor plugin files.",
            schema_ai_sync(),
        ),
        (
            "deslop_review_copy",
            "Generate the complete blinded self-explanatory copy review packet (help + rules + skills).",
            schema_empty(),
        ),
    ];
    let tools: Vec<Value> = specs
        .into_iter()
        .map(|(name, desc, schema)| {
            let mut m = BTreeMap::new();
            m.insert("name".to_string(), Value::Str(name.to_string()));
            m.insert("description".to_string(), Value::Str(desc.to_string()));
            m.insert("inputSchema".to_string(), schema);
            Value::Object(m)
        })
        .collect();
    let mut root = BTreeMap::new();
    root.insert("tools".to_string(), Value::Array(tools));
    Value::Object(root)
}

fn schema_empty() -> Value {
    obj_schema(&[], &[])
}

fn schema_cwd_only() -> Value {
    obj_schema(
        &[("cwd", "string", "Repository directory path (default '.')")],
        &[],
    )
}

fn schema_check() -> Value {
    obj_schema(
        &[
            ("cwd", "string", "Repository directory path (default '.')"),
            (
                "lang",
                "string",
                "Optional filter: rust, go, typescript, or wire",
            ),
            ("changed", "boolean", "Only scan uncommitted files"),
            ("strict", "boolean", "Fail on warnings as well as errors"),
        ],
        &[],
    )
}

fn schema_gate() -> Value {
    obj_schema(
        &[
            ("cwd", "string", "Repository directory path (default '.')"),
            (
                "phase",
                "string",
                "pre-commit or post-build (default post-build)",
            ),
            ("lang", "string", "Optional language filter"),
            (
                "strict",
                "boolean",
                "Fail on warnings or missing optional tools",
            ),
            (
                "receipt",
                "string",
                "Optional path to write verification receipt JSON",
            ),
        ],
        &[],
    )
}

fn schema_inspect() -> Value {
    obj_schema(
        &[
            ("cwd", "string", "Repository directory path (default '.')"),
            ("receipt", "string", "Single receipt path to inspect"),
            ("base", "string", "Base receipt path when diffing"),
            ("head", "string", "Head receipt path when diffing"),
        ],
        &[],
    )
}

fn schema_waive() -> Value {
    obj_schema(
        &[
            ("cwd", "string", "Repository directory path (default '.')"),
            ("rule", "string", "Exact rule ID to waive"),
            (
                "reason",
                "string",
                "Substantive technical reason (>= 12 chars)",
            ),
            ("file", "string", "Optional file scope restriction"),
            (
                "expires_on",
                "string",
                "Optional YYYY-MM-DD expiration date",
            ),
        ],
        &["rule", "reason"],
    )
}

fn schema_ai_sync() -> Value {
    obj_schema(
        &[
            ("cwd", "string", "Target directory path (default '.')"),
            (
                "check",
                "boolean",
                "Check drift read-only without writing files",
            ),
        ],
        &[],
    )
}

fn obj_schema(props: &[(&str, &str, &str)], required: &[&str]) -> Value {
    let mut prop_map = BTreeMap::new();
    for &(name, ty, desc) in props {
        let mut p = BTreeMap::new();
        p.insert("type".to_string(), Value::Str(ty.to_string()));
        p.insert("description".to_string(), Value::Str(desc.to_string()));
        prop_map.insert(name.to_string(), Value::Object(p));
    }
    let mut root = BTreeMap::new();
    root.insert("type".to_string(), Value::Str("object".to_string()));
    root.insert("properties".to_string(), Value::Object(prop_map));
    if !required.is_empty() {
        root.insert(
            "required".to_string(),
            Value::Array(
                required
                    .iter()
                    .map(|r| Value::Str((*r).to_string()))
                    .collect(),
            ),
        );
    }
    Value::Object(root)
}
