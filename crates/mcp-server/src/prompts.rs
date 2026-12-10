//! Guided MCP prompts (`prompts/list` and `prompts/get`) backed by canonical `ai/` skills.

use std::collections::BTreeMap;

use ai_harness::catalog::SKILLS;
use core_contract::json::Value;

struct PromptSpec {
    name: &'static str,
    skill_slug: &'static str,
    description: &'static str,
    arg_name: &'static str,
    arg_desc: &'static str,
}

const PROMPT_SPECS: &[PromptSpec] = &[
    PromptSpec {
        name: "rust_metacognition",
        skill_slug: "rust-metacognition",
        description: "Reason across Domain, Design, and Mechanics layers before editing Rust or adding `.clone()`.",
        arg_name: "target",
        arg_desc: "Optional file, crate, or compiler error (e.g. E0382) to analyze",
    },
    PromptSpec {
        name: "rust_review",
        skill_slug: "rust-review",
        description: "Audit Rust code by priority (Soundness, Errors, API, Idioms, Docs/Tests) with concrete rule citations.",
        arg_name: "target",
        arg_desc: "Optional file, module, crate, or diff scope to review",
    },
    PromptSpec {
        name: "rust_port",
        skill_slug: "rust-port",
        description: "Migrate C/C++/Python/Go/JS/TS modules to idiomatic Rust with behavioral-parity tests and PORTING.md.",
        arg_name: "target",
        arg_desc: "Optional source file, module, or service being ported to Rust",
    },
    PromptSpec {
        name: "deletion_first_audit",
        skill_slug: "deletion-first-audit",
        description: "Identify dead code, redundant abstractions, and over-engineered knobs to delete before refactoring.",
        arg_name: "target",
        arg_desc: "Optional directory or module path to audit for deletion",
    },
    PromptSpec {
        name: "copy_clarity_review",
        skill_slug: "copy-clarity-review",
        description: "Review CLI help, diagnostics, and skills for first-read self-explanatory clarity.",
        arg_name: "target",
        arg_desc: "Optional component or copy surface to inspect",
    },
];

/// Renders the MCP `prompts/list` response payload.
#[must_use]
pub(crate) fn prompts_list() -> Value {
    let items: Vec<Value> = PROMPT_SPECS
        .iter()
        .map(|spec| {
            let mut arg = BTreeMap::new();
            arg.insert("name".to_string(), Value::Str(spec.arg_name.to_string()));
            arg.insert(
                "description".to_string(),
                Value::Str(spec.arg_desc.to_string()),
            );
            arg.insert("required".to_string(), Value::Bool(false));

            let mut m = BTreeMap::new();
            m.insert("name".to_string(), Value::Str(spec.name.to_string()));
            m.insert(
                "description".to_string(),
                Value::Str(spec.description.to_string()),
            );
            m.insert(
                "arguments".to_string(),
                Value::Array(vec![Value::Object(arg)]),
            );
            Value::Object(m)
        })
        .collect();
    let mut root = BTreeMap::new();
    root.insert("prompts".to_string(), Value::Array(items));
    Value::Object(root)
}

/// Resolves an MCP `prompts/get` request by prompt name.
///
/// # Errors
/// Returns `(jsonrpc_code, message)` when `name` is missing or unknown.
pub(crate) fn prompts_get(
    name: &str,
    arguments: Option<&BTreeMap<String, Value>>,
) -> Result<Value, (i64, String)> {
    if name.trim().is_empty() {
        return Err((
            -32602,
            "Missing prompt 'name' in prompts/get params. Call `prompts/list` to see valid prompts."
                .to_string(),
        ));
    }
    let Some(spec) = PROMPT_SPECS.iter().find(|p| p.name == name) else {
        return Err((
            -32602,
            format!(
                "Unknown prompt '{name}'. Valid prompts: rust_metacognition, rust_review, rust_port, deletion_first_audit, copy_clarity_review."
            ),
        ));
    };
    let skill_md = SKILLS
        .iter()
        .find(|s| s.slug == spec.skill_slug)
        .map_or(spec.description, |s| s.markdown);

    let target = arguments
        .and_then(|a| a.get(spec.arg_name))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let text = match target {
        Some(t) => format!("Target scope: `{t}`\n\n{skill_md}"),
        None => skill_md.to_string(),
    };

    let mut content = BTreeMap::new();
    content.insert("type".to_string(), Value::Str("text".to_string()));
    content.insert("text".to_string(), Value::Str(text));

    let mut msg = BTreeMap::new();
    msg.insert("role".to_string(), Value::Str("user".to_string()));
    msg.insert("content".to_string(), Value::Object(content));

    let mut root = BTreeMap::new();
    root.insert(
        "description".to_string(),
        Value::Str(spec.description.to_string()),
    );
    root.insert(
        "messages".to_string(),
        Value::Array(vec![Value::Object(msg)]),
    );
    Ok(Value::Object(root))
}
