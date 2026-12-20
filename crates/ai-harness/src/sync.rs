//! Deterministic generator and drift checker for Antigravity, Claude Code, Codex, and Cursor plugin trees.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use core_io::atomic_write;
use serde_json::{Map, Value, json};

use crate::catalog::{
    AGENTS, EVAL_RUBRIC_MD, PRINCIPLES_MD, SKILLS, skill_disables_model_invocation,
};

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
        json!({
            "in_sync": self.in_sync,
            "total_files": self.total_files,
            "unchanged": self.unchanged,
            "written": self.written,
            "drifted": self.drifted,
        })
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
    map.insert(
        ".codex-plugin/plugin.json".to_string(),
        render_codex_manifest(),
    );
    map.insert("hooks/hooks.json".to_string(), render_stop_hooks_json());

    for skill in SKILLS {
        map.insert(
            format!("skills/{}/SKILL.md", skill.slug),
            skill.markdown.to_string(),
        );
        if skill_disables_model_invocation(skill) {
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
        if skill_disables_model_invocation(skill) {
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
        json!("https://agent-plugins.org/schemas/1.0.0/plugin.schema.json"),
    );
    m.insert("skills".to_string(), json!("./skills/"));
    m.insert("agents".to_string(), json!("./agents/"));
    let root = Value::Object(m);
    format!("{root:#}\n")
}

fn render_claude_manifest() -> String {
    let mut m = common_manifest_fields();
    m.insert(
        "$schema".to_string(),
        json!("https://json.schemastore.org/claude-code-plugin-manifest.json"),
    );
    m.insert("displayName".to_string(), json!("deslop"));
    let root = Value::Object(m);
    format!("{root:#}\n")
}

fn render_cursor_manifest() -> String {
    let mut m = common_manifest_fields();
    m.insert("displayName".to_string(), json!("deslop"));
    m.insert("skills".to_string(), json!("./skills/"));
    m.insert("agents".to_string(), json!("./agents/"));
    let root = Value::Object(m);
    format!("{root:#}\n")
}

fn render_codex_manifest() -> String {
    let mut m = common_manifest_fields();
    m.insert(
        "interface".to_string(),
        json!({
            "displayName": "deslop",
            "shortDescription": "Run deterministic deslop Stop-Gate checks before finishing a turn.",
            "category": "Developer Tools",
            "capabilities": ["Hooks"],
        }),
    );
    let root = Value::Object(m);
    format!("{root:#}\n")
}

fn render_stop_hooks_json() -> String {
    let doc = json!({
        "description": "Run deterministic deslop Stop-Gate checks before finishing work in repositories enabling [gate].stop_gate = true.",
        "hooks": {
            "Stop": [
                {
                    "hooks": [
                        {
                            "type": "command",
                            "command": "deslop hook stop-gate",
                            "timeout": 30,
                            "statusMessage": "Running deslop Stop-Gate..."
                        }
                    ]
                }
            ]
        }
    });
    format!("{doc:#}\n")
}

fn common_manifest_fields() -> Map<String, Value> {
    let mut m = Map::new();
    m.insert("name".to_string(), json!("deslop"));
    m.insert("version".to_string(), json!("0.1.0"));
    m.insert(
        "description".to_string(),
        json!("Lean static checks, verification receipts, and engineering workflows for Rust, Go, and TypeScript."),
    );
    m.insert("license".to_string(), json!("MIT"));
    m.insert(
        "keywords".to_string(),
        json!(["deslop", "rust", "go", "typescript", "verification"]),
    );
    m
}
