//! JSON Schema definitions for MCP `tools/list`.

use std::collections::BTreeMap;

use core_contract::json::Value;

pub(crate) fn tool_definitions() -> Value {
    let specs = [
        (
            "deslop_doctor",
            "Check installed toolchains (Rust/Go/TypeScript) and conflicting RUSTC_WRAPPER compiler-cache settings.",
            schema_cwd_only(),
        ),
        (
            "deslop_check",
            "Run sub-second static checks (layer D0, zero compiler or AI) across Rust, Go, TypeScript, and Wire contracts.",
            schema_check(),
        ),
        (
            "deslop_gate",
            "Run static checks (D0) plus compiler/linter/test checks (D1) and optionally write a verification receipt.",
            schema_gate(),
        ),
        (
            "deslop_inspect",
            "Read a single verification receipt (read-only) or diff base vs. head receipts for regressions.",
            schema_inspect(),
        ),
        (
            "deslop_waive",
            "Record a justified rule exception in .deslop/waivers.json (rejects trivial placeholders; marks receipts TAINTED).",
            schema_waive(),
        ),
        (
            "deslop_deps",
            "Analyze Cargo.lock for duplicate crate versions and native C TLS/OpenSSL crates (such as openssl-sys / native-tls).",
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
            ("cwd", "string", "Repository directory path (default: '.')"),
            (
                "lang",
                "string",
                "Optional language filter: rust, go, typescript, ts, or wire (default: all languages)",
            ),
            (
                "changed",
                "boolean",
                "Only scan uncommitted files (default: false)",
            ),
            (
                "strict",
                "boolean",
                "Treat warnings as errors when setting isError (default: false)",
            ),
        ],
        &[],
    )
}

fn schema_gate() -> Value {
    obj_schema(
        &[
            ("cwd", "string", "Repository directory path (default: '.')"),
            (
                "phase",
                "string",
                "Verification phase: pre-commit (static checks only), post-build (static + compiler/linter/test checks), or pre-pr (default: post-build)",
            ),
            (
                "lang",
                "string",
                "Optional language filter: rust, go, typescript, ts, or wire (default: auto-detect all languages)",
            ),
            (
                "strict",
                "boolean",
                "Fail on warnings or degraded steps when optional tools are missing (default: false)",
            ),
            (
                "receipt",
                "string",
                "Optional relative path to write verification receipt JSON (default: omitted; no file written unless set)",
            ),
        ],
        &[],
    )
}

fn schema_inspect() -> Value {
    obj_schema(
        &[
            ("cwd", "string", "Repository directory path (default: '.')"),
            (
                "receipt",
                "string",
                "Single receipt path to inspect (default: '.deslop/receipt.json'; read-only, returns isError: false unless unreadable/malformed)",
            ),
            (
                "base",
                "string",
                "Base receipt path for diffing (must be provided together with 'head'; overrides 'receipt')",
            ),
            (
                "head",
                "string",
                "Head receipt path for diffing (must be provided together with 'base'; overrides 'receipt')",
            ),
        ],
        &[],
    )
}

fn schema_waive() -> Value {
    obj_schema(
        &[
            ("cwd", "string", "Repository directory path (default: '.')"),
            (
                "rule",
                "string",
                "Exact rule ID to waive (active waivers mark receipts TAINTED)",
            ),
            (
                "reason",
                "string",
                "Substantive technical reason (>= 12 chars, non-placeholder)",
            ),
            (
                "file",
                "string",
                "Optional workspace-relative POSIX file path (for example 'src/lib.rs') limiting this waiver",
            ),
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
            ("cwd", "string", "Target directory path (default: '.')"),
            (
                "check",
                "boolean",
                "Check drift read-only without writing files (default: false)",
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
