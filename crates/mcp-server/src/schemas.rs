//! JSON Schema, `outputSchema`, and tool annotations for MCP `tools/list`.

use std::collections::BTreeMap;

use core_contract::json::Value;

#[derive(Clone, Copy)]
struct ToolMeta {
    name: &'static str,
    description: &'static str,
    read_only: bool,
    idempotent: bool,
}

pub(crate) fn tool_definitions() -> Value {
    let specs = [
        (
            ToolMeta {
                name: "deslop_doctor",
                description: "Check installed toolchains (Rust/Go/TypeScript), rust-analyzer, kache/worktree setup, and conflicting RUSTC_WRAPPER settings.",
                read_only: true,
                idempotent: true,
            },
            schema_cwd_only(),
            output_object_schema(&[("blocking", "boolean"), ("checks", "array")]),
        ),
        (
            ToolMeta {
                name: "deslop_check",
                description: "Run sub-second static checks (layer D0, zero compiler or AI) across Rust, Go, TypeScript, and Wire contracts.",
                read_only: true,
                idempotent: true,
            },
            schema_check(),
            output_object_schema(&[
                ("errors", "integer"),
                ("warnings", "integer"),
                ("score", "integer"),
                ("truncated", "boolean"),
                ("findings", "array"),
            ]),
        ),
        (
            ToolMeta {
                name: "deslop_gate",
                description: "Run static checks (D0) plus compiler/linter/test/doc checks (D1) and optionally write a verification receipt.",
                read_only: false,
                idempotent: true,
            },
            schema_gate(),
            output_object_schema(&[
                ("status", "string"),
                ("tainted", "boolean"),
                ("verified_steps", "array"),
                ("failed_steps", "array"),
            ]),
        ),
        (
            ToolMeta {
                name: "deslop_inspect",
                description: "Read a single verification receipt (read-only) or diff base vs. head receipts for regressions.",
                read_only: true,
                idempotent: true,
            },
            schema_inspect(),
            output_object_schema(&[("mode", "string")]),
        ),
        (
            ToolMeta {
                name: "deslop_deps",
                description: "Analyze Cargo.lock and workspace Cargo.toml files for duplicate crate versions, git deps, native TLS crates, and declared features.",
                read_only: true,
                idempotent: true,
            },
            schema_cwd_only(),
            output_object_schema(&[
                ("total_packages", "integer"),
                ("duplicate_crates", "object"),
                ("native_tls_crates", "array"),
                ("git_crates", "array"),
                ("declared_features", "object"),
            ]),
        ),
        (
            ToolMeta {
                name: "deslop_ai_sync",
                description: "Generate or drift-check Antigravity, Claude Code, Codex, and Cursor plugin files.",
                read_only: false,
                idempotent: true,
            },
            schema_ai_sync(),
            output_object_schema(&[
                ("in_sync", "boolean"),
                ("total_files", "integer"),
                ("drifted", "array"),
            ]),
        ),
        (
            ToolMeta {
                name: "deslop_review_copy",
                description: "Generate the complete blinded self-explanatory copy review packet (help + rules + skills).",
                read_only: true,
                idempotent: true,
            },
            schema_empty(),
            output_object_schema(&[("packet_markdown", "string")]),
        ),
        (
            ToolMeta {
                name: "deslop_selftest",
                description: "Plant deliberately broken and clean fixtures in a temporary folder and verify deslop rules and receipt diffs catch every defect.",
                read_only: true,
                idempotent: true,
            },
            schema_selftest(),
            output_object_schema(&[
                ("passed", "boolean"),
                ("total", "integer"),
                ("caught", "integer"),
                ("failed", "integer"),
                ("rows", "array"),
            ]),
        ),
        (
            ToolMeta {
                name: "deslop_crate_context",
                description: "Inspect edition, MSRV, dependency versions, and ecosystem guidance, or extract a specific crate's real `pub` API offline from workspace or $CARGO_HOME.",
                read_only: false,
                idempotent: true,
            },
            schema_crate_context(),
            output_object_schema(&[("markdown", "string")]),
        ),
    ];

    let tools: Vec<Value> = specs
        .into_iter()
        .map(|(meta, schema, out_schema)| {
            let mut ann = BTreeMap::new();
            ann.insert("readOnlyHint".to_string(), Value::Bool(meta.read_only));
            ann.insert("destructiveHint".to_string(), Value::Bool(false));
            ann.insert("idempotentHint".to_string(), Value::Bool(meta.idempotent));

            let mut m = BTreeMap::new();
            m.insert("name".to_string(), Value::Str(meta.name.to_string()));
            m.insert(
                "description".to_string(),
                Value::Str(meta.description.to_string()),
            );
            m.insert("inputSchema".to_string(), schema);
            m.insert("outputSchema".to_string(), out_schema);
            m.insert("annotations".to_string(), Value::Object(ann));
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
            (
                "summary_only",
                "boolean",
                "Return counts, score, and summary text without per-finding details (default: false)",
            ),
            (
                "max_findings",
                "integer",
                "Maximum findings to include in output before truncating (default: 50)",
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
                "Verification phase: pre-commit (static checks only), post-build (static + compiler/linter/test/doc checks), or pre-pr (default: post-build)",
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

fn schema_selftest() -> Value {
    obj_schema(
        &[(
            "keep",
            "boolean",
            "Preserve temporary scratch fixtures on disk for manual inspection (default: false)",
        )],
        &[],
    )
}

fn schema_crate_context() -> Value {
    obj_schema(
        &[
            (
                "cwd",
                "string",
                "Rust repository directory path (default: '.')",
            ),
            (
                "crate_name",
                "string",
                "Optional crate package name to inspect its real `pub` API, features, and crate docs offline from workspace or $CARGO_HOME",
            ),
            (
                "write",
                "boolean",
                "Write rendered project context atomically to .deslop/crate-context.md (ignored when `crate_name` is set; default: false)",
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

fn output_object_schema(props: &[(&str, &str)]) -> Value {
    let mut prop_map = BTreeMap::new();
    for &(name, ty) in props {
        let mut p = BTreeMap::new();
        p.insert("type".to_string(), Value::Str(ty.to_string()));
        prop_map.insert(name.to_string(), Value::Object(p));
    }
    let mut root = BTreeMap::new();
    root.insert("type".to_string(), Value::Str("object".to_string()));
    root.insert("properties".to_string(), Value::Object(prop_map));
    Value::Object(root)
}
