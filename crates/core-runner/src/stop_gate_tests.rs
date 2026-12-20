use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use core_contract::types::{Finding, Lang, RuleProbe, RuleSpec, Severity, StepResult, StrictMode};
use core_scanner::walker::read_file_text;
use serde_json::json;

use super::{
    MAX_DISPLAYED_FINDINGS, STATE_SCHEMA_VERSION, StopGateActivation, StopGateOptions,
    StopHookDecision, format_findings_list, load_state, run_stop_gate, session_state_path,
};
use crate::pack::LanguagePack;
use crate::runner::ScanScope;

static SG_SEQ: AtomicU64 = AtomicU64::new(0);

struct StubPack {
    warning_only: bool,
}

impl LanguagePack for StubPack {
    fn lang(&self) -> Lang {
        Lang::Rust
    }
    fn rules(&self) -> &'static [RuleSpec] {
        &[]
    }
    fn rule_probes(&self) -> &'static [RuleProbe] {
        &[]
    }
    fn detect(&self, root: &Path) -> bool {
        root.join("src/lib.rs").is_file()
    }
    fn scan_static(&self, ctx: &crate::pack::ScanContext<'_>) -> crate::pack::PackScan {
        let mut findings = Vec::new();
        for f in ctx.files {
            if let Some(raw) = read_file_text(f) {
                for (idx, line) in raw.lines().enumerate() {
                    if line.contains(".unwrap()") {
                        findings.push(Finding {
                            rule_id: "RUST_PROD_UNWRAP".to_string(),
                            lang: Lang::Rust,
                            layer: core_contract::types::Layer::StaticD0,
                            severity: if self.warning_only {
                                Severity::Warning
                            } else {
                                Severity::Error
                            },
                            file: f.rel_path.clone(),
                            line: idx + 1,
                            what: "unwrap found".to_string(),
                            why: "can panic".to_string(),
                            fix: "use ?".to_string(),
                            snippet: line.trim().to_string(),
                        });
                    }
                }
            }
        }
        crate::pack::PackScan {
            findings,
            ..crate::pack::PackScan::default()
        }
    }
    fn run_build_steps(&self, _ctx: &crate::pack::GateContext<'_>) -> Vec<StepResult> {
        Vec::new()
    }
    fn doctor_probes(&self, _root: &Path) -> Vec<crate::pack::DoctorCheck> {
        Vec::new()
    }
    fn init_actions(&self, _root: &Path) -> Vec<crate::pack::InitAction> {
        Vec::new()
    }
}

fn make_finding(idx: usize) -> Finding {
    Finding {
        rule_id: "RUST_PROD_UNWRAP".to_string(),
        lang: Lang::Rust,
        layer: core_contract::types::Layer::StaticD0,
        severity: Severity::Error,
        file: "src/lib.rs".to_string(),
        line: idx + 1,
        what: format!("finding {idx}"),
        why: "can panic".to_string(),
        fix: "use ?".to_string(),
        snippet: String::new(),
    }
}

#[test]
fn stop_gate_blocks_once_allows_repeated_and_caps_rounds_and_runtime_errors() {
    let id = SG_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("deslop-sg-{}-{id}", std::process::id()));
    let state_dir =
        std::env::temp_dir().join(format!("deslop-sg-state-{}-{id}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&state_dir);
    fs::create_dir_all(dir.join("src")).unwrap();
    let lib = dir.join("src/lib.rs");
    fs::write(&lib, "pub fn f(x: Option<i32>) -> i32 { x.unwrap() }\n").unwrap();

    let pack = StubPack {
        warning_only: false,
    };
    let packs: [&dyn LanguagePack; 1] = [&pack];
    let opts = StopGateOptions {
        cwd_override: Some(dir.clone()),
        session_id_override: Some("sess1".to_string()),
        scope: ScanScope::FullRepo,
        strict: StrictMode::Standard,
        activation: StopGateActivation::RespectConfig,
        max_rounds_override: Some(2),
        state_dir: state_dir.clone(),
    };

    assert_eq!(
        run_stop_gate(&opts, None, &packs),
        StopHookDecision::AllowSilent
    );

    fs::write(dir.join("deslop.toml"), "bogus_invalid = 1\n").unwrap();
    assert!(matches!(
        run_stop_gate(&opts, None, &packs),
        StopHookDecision::Block(_)
    ));
    assert!(matches!(
        run_stop_gate(&opts, None, &packs),
        StopHookDecision::AllowWithMessage(_)
    ));

    fs::write(dir.join("deslop.toml"), "[gate]\nstop_gate = true\n").unwrap();
    let d1 = run_stop_gate(&opts, None, &packs);
    assert!(matches!(d1, StopHookDecision::Block(ref m) if m.contains("RUST_PROD_UNWRAP")));

    let d2 = run_stop_gate(&opts, None, &packs);
    assert!(matches!(
        d2,
        StopHookDecision::AllowWithMessage(ref m) if m.contains("remain unchanged")
    ));

    fs::write(&lib, "pub fn f(x: Option<i32>) -> i32 { x.unwrap_or(0) }\n").unwrap();
    assert_eq!(
        run_stop_gate(&opts, None, &packs),
        StopHookDecision::AllowSilent
    );

    // Clean pass resets rounds: a fresh error blocks at 1/2, then a changed error hits cap.
    fs::write(&lib, "pub fn g(x: Option<i32>) -> i32 { x.unwrap() }\n").unwrap();
    assert!(matches!(
        run_stop_gate(&opts, None, &packs),
        StopHookDecision::Block(ref m) if m.contains("round 1/2")
    ));
    fs::write(
        &lib,
        "pub fn g(x: Option<i32>) -> i32 {\n    x.unwrap()\n}\n",
    )
    .unwrap();
    assert!(matches!(
        run_stop_gate(&opts, None, &packs),
        StopHookDecision::AllowWithMessage(ref m) if m.contains("Reached max rounds (2)")
    ));

    // Verify stdin cwd/session_id fallback works when overrides are unset.
    let stdin_opts = StopGateOptions {
        cwd_override: None,
        session_id_override: None,
        ..opts
    };
    let stdin = serde_json::json!({
        "cwd": dir.to_string_lossy(),
        "session_id": "from-stdin"
    })
    .to_string();
    assert!(matches!(
        run_stop_gate(&stdin_opts, Some(&stdin), &packs),
        StopHookDecision::Block(ref m) if m.contains("round 1/2")
    ));

    let state = load_state(&session_state_path(&state_dir, &dir, "from-stdin"));
    assert_eq!(state.schema_version, STATE_SCHEMA_VERSION);

    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&state_dir);
}

#[test]
fn stop_gate_warnings_json_truncation_and_session_path_sanitization() {
    assert_eq!(StopHookDecision::AllowSilent.to_json_value(), json!({}));
    assert_eq!(
        StopHookDecision::AllowWithMessage("warn".into()).to_json_value(),
        json!({ "systemMessage": "warn" })
    );
    assert_eq!(
        StopHookDecision::Block("err".into()).to_json_value(),
        json!({ "decision": "block", "reason": "err" })
    );

    let items: Vec<Finding> = (0..(MAX_DISPLAYED_FINDINGS + 2))
        .map(make_finding)
        .collect();
    let exact: Vec<&Finding> = items.iter().take(MAX_DISPLAYED_FINDINGS).collect();
    let over: Vec<&Finding> = items.iter().collect();
    assert!(!format_findings_list(&exact).contains("more finding(s)"));
    assert!(format_findings_list(&over).contains("... and 2 more finding(s)."));

    let base = Path::new("/tmp/deslop-state-check");
    let root = Path::new("/tmp/deslop-repo-check");
    assert!(session_state_path(base, root, "ok_name-1.2").ends_with("ok_name-1.2.json"));
    for unsafe_id in [".", "..", "a/b"] {
        let name = session_state_path(base, root, unsafe_id)
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        assert!(
            name.starts_with("s-"),
            "expected hashed name for {unsafe_id}: {name}"
        );
    }

    let id = SG_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("deslop-sgw-{}-{id}", std::process::id()));
    let state_dir =
        std::env::temp_dir().join(format!("deslop-sgw-state-{}-{id}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&state_dir);
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(dir.join("deslop.toml"), "[gate]\nstop_gate = true\n").unwrap();
    fs::write(
        dir.join("src/lib.rs"),
        "pub fn f(x: Option<i32>) -> i32 { x.unwrap() }\n",
    )
    .unwrap();

    let warn_pack = StubPack { warning_only: true };
    let packs: [&dyn LanguagePack; 1] = [&warn_pack];
    let opts = StopGateOptions {
        cwd_override: Some(dir.clone()),
        session_id_override: Some("warn-sess".into()),
        scope: ScanScope::FullRepo,
        strict: StrictMode::Standard,
        activation: StopGateActivation::RespectConfig,
        max_rounds_override: Some(2),
        state_dir: state_dir.clone(),
    };
    assert!(matches!(
        run_stop_gate(&opts, None, &packs),
        StopHookDecision::AllowWithMessage(ref m) if m.contains("0 error(s), 1 warning(s)")
    ));
    assert_eq!(
        run_stop_gate(&opts, None, &packs),
        StopHookDecision::AllowSilent
    );
    let strict_opts = StopGateOptions {
        strict: StrictMode::Strict,
        ..opts
    };
    assert!(matches!(
        run_stop_gate(&strict_opts, None, &packs),
        StopHookDecision::Block(_)
    ));

    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&state_dir);
}
