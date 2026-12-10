//! Deterministic generator and drift checker for Antigravity, Claude Code, Codex, and Cursor plugin trees.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use core_contract::fs_util::atomic_write;
use core_contract::json::{JsonStyle, Value, int_from_usize, to_json_string};

use crate::catalog::{AGENTS, EVAL_RUBRIC_MD, PRINCIPLES_MD, SKILLS};

/// Whether `sync_harnesses` writes missing/updated files or checks without touching disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncMode {
    /// Atomically write any missing or outdated harness files.
    Write,
    /// Read-only verification failing if any generated file drifted from `ai/`.
    Check,
}

/// Summary returned by `sync_harnesses`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncReport {
    /// True when every generated file matches the canonical `ai/` source.
    pub in_sync: bool,
    /// Total number of managed files rendered across all 4 harnesses.
    pub total_files: usize,
    /// Relative paths created or updated (non-empty only in `SyncMode::Write`).
    pub written: Vec<String>,
    /// Relative paths whose on-disk contents differed from canonical expectations (non-empty in `SyncMode::Check`).
    pub drifted: Vec<String>,
    /// Count of files already identical on disk.
    pub unchanged: usize,
}

impl SyncReport {
    /// Serializes this harness sync report into a typed JSON object.
    #[must_use]
    pub fn to_json_value(&self) -> Value {
        let mut m = BTreeMap::new();
        m.insert("in_sync".to_string(), Value::Bool(self.in_sync));
        m.insert("total_files".to_string(), int_from_usize(self.total_files));
        m.insert("unchanged".to_string(), int_from_usize(self.unchanged));
        m.insert(
            "written".to_string(),
            Value::Array(self.written.iter().cloned().map(Value::Str).collect()),
        );
        m.insert(
            "drifted".to_string(),
            Value::Array(self.drifted.iter().cloned().map(Value::Str).collect()),
        );
        Value::Object(m)
    }
}

/// Generates or drift-checks plugin manifests, skills, Codex policies, and agents under `out_root`.
///
/// # Errors
/// Returns a self-explanatory error if filesystem writes fail or if stale files exist.
pub fn sync_harnesses(out_root: &Path, mode: SyncMode) -> Result<SyncReport, String> {
    let expected = build_expected_files();
    let total_files = expected.len();
    let mut written = Vec::new();
    let mut drifted = Vec::new();
    let mut unchanged = 0usize;

    for (rel_path, content) in expected {
        let full = out_root.join(&rel_path);
        let matches = fs::read_to_string(&full).is_ok_and(|disk| disk == content);
        if matches {
            unchanged += 1;
            continue;
        }
        match mode {
            SyncMode::Check => drifted.push(rel_path),
            SyncMode::Write => {
                atomic_write(&full, content.as_bytes()).map_err(|err| {
                    format!(
                        "Failed writing generated harness file '{}': {err}.",
                        full.display()
                    )
                })?;
                written.push(rel_path);
            }
        }
    }

    let extra_stale = find_stale_openai_yaml(out_root);
    for stale_rel in extra_stale {
        if mode == SyncMode::Check {
            drifted.push(stale_rel);
        } else {
            let full = out_root.join(&stale_rel);
            let _ = fs::remove_file(&full);
            written.push(format!("{stale_rel} (removed)"));
        }
    }

    Ok(SyncReport {
        in_sync: drifted.is_empty(),
        total_files,
        written,
        drifted,
        unchanged,
    })
}

fn build_expected_files() -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    map.insert("plugin.json".to_string(), render_antigravity_manifest());
    map.insert(
        ".claude-plugin/plugin.json".to_string(),
        render_claude_manifest(),
    );
    map.insert(
        ".cursor-plugin/plugin.json".to_string(),
        render_cursor_manifest(),
    );

    for skill in SKILLS {
        map.insert(
            format!("skills/{}/SKILL.md", skill.slug),
            skill.markdown.to_string(),
        );
        if skill.disable_model_invocation {
            map.insert(
                format!("skills/{}/agents/openai.yaml", skill.slug),
                "policy:\n  allow_implicit_invocation: false\n".to_string(),
            );
        }
    }

    for agent in AGENTS {
        map.insert(
            format!("agents/{}.md", agent.slug),
            agent.markdown.to_string(),
        );
    }

    map.insert(
        "skills/deslop-router/references/principles.md".to_string(),
        PRINCIPLES_MD.to_string(),
    );
    map.insert(
        "skills/deslop-router/references/eval-rubric.md".to_string(),
        EVAL_RUBRIC_MD.to_string(),
    );

    map
}

fn find_stale_openai_yaml(out_root: &Path) -> Vec<String> {
    let mut stale = Vec::new();
    for skill in SKILLS {
        if skill.disable_model_invocation {
            continue;
        }
        let rel = format!("skills/{}/agents/openai.yaml", skill.slug);
        if out_root.join(&rel).is_file() {
            stale.push(rel);
        }
    }
    stale
}

fn render_antigravity_manifest() -> String {
    let mut m = common_manifest_fields();
    m.insert(
        "$schema".to_string(),
        Value::Str("https://agent-plugins.org/schemas/1.0.0/plugin.schema.json".to_string()),
    );
    m.insert("skills".to_string(), Value::Str("./skills/".to_string()));
    m.insert("agents".to_string(), Value::Str("./agents/".to_string()));
    to_json_string(&Value::Object(m), JsonStyle::Pretty)
}

fn render_claude_manifest() -> String {
    let mut m = common_manifest_fields();
    m.insert(
        "$schema".to_string(),
        Value::Str("https://json.schemastore.org/claude-code-plugin-manifest.json".to_string()),
    );
    m.insert("displayName".to_string(), Value::Str("deslop".to_string()));
    to_json_string(&Value::Object(m), JsonStyle::Pretty)
}

fn render_cursor_manifest() -> String {
    let mut m = common_manifest_fields();
    m.insert("displayName".to_string(), Value::Str("deslop".to_string()));
    m.insert("skills".to_string(), Value::Str("./skills/".to_string()));
    m.insert("agents".to_string(), Value::Str("./agents/".to_string()));
    to_json_string(&Value::Object(m), JsonStyle::Pretty)
}

fn common_manifest_fields() -> BTreeMap<String, Value> {
    let mut m = BTreeMap::new();
    m.insert("name".to_string(), Value::Str("deslop".to_string()));
    m.insert("version".to_string(), Value::Str("0.1.0".to_string()));
    m.insert(
        "description".to_string(),
        Value::Str(
            "Zero-dependency static checks, verification receipts, and engineering workflows for Rust, Go, and TypeScript."
                .to_string(),
        ),
    );
    m.insert("license".to_string(), Value::Str("MIT".to_string()));
    m.insert(
        "keywords".to_string(),
        Value::Array(
            ["deslop", "rust", "go", "typescript", "verification"]
                .into_iter()
                .map(|k| Value::Str(k.to_string()))
                .collect(),
        ),
    );
    m
}
