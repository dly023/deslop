//! Verification tests for deterministic 4-harness generation and drift detection.

use std::fs;
use std::sync::atomic::{AtomicU64, Ordering};

use ai_harness::catalog::AGENTS;
use ai_harness::review_packet::build_copy_review_packet;
use ai_harness::sync::{SyncMode, sync_harnesses};
use core_contract::types::{Lang, Layer, RuleSpec, Severity};

static SYNC_SEQ: AtomicU64 = AtomicU64::new(0);

#[test]
fn sync_writes_all_harnesses_detects_drift_and_enforces_codex_and_agent_rules() {
    let id = SYNC_SEQ.fetch_add(1, Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!("deslop-ai-sync-{}-{id}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();

    let first = sync_harnesses(&root, SyncMode::Write).unwrap();
    assert!(!first.written.is_empty());
    assert!(root.join("plugin.json").is_file());
    assert!(root.join(".claude-plugin/plugin.json").is_file());
    assert!(root.join(".cursor-plugin/plugin.json").is_file());
    assert!(root.join(".codex-plugin/plugin.json").is_file());
    assert!(root.join("hooks/hooks.json").is_file());
    assert!(
        root.join("skills/deslop-router/agents/openai.yaml")
            .is_file()
    );
    assert!(
        !root
            .join("skills/setup-deslop/agents/openai.yaml")
            .is_file()
    );
    assert!(
        !root
            .join("skills/rust-metacognition/agents/openai.yaml")
            .is_file()
    );
    assert!(root.join("skills/rust-review/agents/openai.yaml").is_file());
    assert!(root.join("skills/rust-port/agents/openai.yaml").is_file());
    assert!(root.join("skills/rust-metacognition/SKILL.md").is_file());
    assert!(root.join("skills/rust-review/SKILL.md").is_file());
    assert!(root.join("skills/rust-port/SKILL.md").is_file());
    assert!(root.join("agents/copy-clarity-reviewer.md").is_file());

    let reviewer_md = fs::read_to_string(root.join("agents/copy-clarity-reviewer.md")).unwrap();
    assert!(
        !reviewer_md.contains("\nmodel:"),
        "Antigravity skips agents defining Cursor model slugs"
    );
    assert!(!AGENTS.is_empty());

    let clean = sync_harnesses(&root, SyncMode::Check).unwrap();
    assert!(clean.in_sync);
    assert!(clean.drifted.is_empty());

    fs::write(root.join("plugin.json"), "{}").unwrap();
    let drifted = sync_harnesses(&root, SyncMode::Check).unwrap();
    assert!(!drifted.in_sync);
    assert_eq!(drifted.drifted, vec!["plugin.json".to_string()]);

    let sample_rule = [RuleSpec {
        id: "DEMO_RULE",
        lang: Lang::Agnostic,
        layer: Layer::StaticD0,
        default_severity: Severity::Error,
        summary: "Concrete problem description for test.",
        why: "Concrete explanation of real impact.",
        fix: "Concrete fix command for operators.",
    }];
    let packet = build_copy_review_packet(&[("root", "usage text")], &[&sample_rule]);
    assert!(packet.contains("DEMO_RULE"));
    assert!(packet.contains("usage text"));

    let _ = fs::remove_dir_all(&root);
}
