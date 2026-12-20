//! End-to-end tests for `--changed-lines`, `--base <rev>`, and `deslop hook stop-gate`.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::Value;

static SEQ: AtomicU64 = AtomicU64::new(0);

fn bin_path() -> &'static str {
    env!("CARGO_BIN_EXE_deslop")
}

fn git(dir: &Path, args: &[&str]) -> Result<(), String> {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .map_err(|e| format!("spawn git {args:?}: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    Ok(())
}

fn init_git_repo(name: &str) -> Result<PathBuf, String> {
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir =
        std::env::temp_dir().join(format!("deslop-sgdiff-{name}-{}-{seq}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("src")).map_err(|e| e.to_string())?;
    git(&dir, &["init", "-b", "main"])?;
    git(&dir, &["config", "user.email", "test@example.com"])?;
    git(&dir, &["config", "user.name", "Tester"])?;
    Ok(dir)
}

fn run_hook_with_stdin(args: &[&str], payload: &str) -> Result<Value, String> {
    let mut child = Command::new(bin_path())
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    let stdin = child
        .stdin
        .as_mut()
        .ok_or_else(|| "missing piped stdin".to_string())?;
    stdin
        .write_all(payload.as_bytes())
        .map_err(|e| e.to_string())?;
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if out.status.code() != Some(0) {
        return Err(format!(
            "hook exited {:?}: {}",
            out.status.code(),
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    serde_json::from_slice(&out.stdout).map_err(|e| e.to_string())
}

#[test]
fn changed_lines_and_base_rev_filter_precisely_and_keep_large_file() {
    let dir = init_git_repo("diff").unwrap();
    fs::write(
        dir.join("Cargo.toml"),
        "[package]\nname = \"diff_demo\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    fs::write(dir.join("deslop.toml"), "max_prod_file_lines = 10\n").unwrap();
    let base_src = "pub fn legacy(x: Option<i32>) -> i32 {\n    x.unwrap()\n}\npub fn ok() -> i32 {\n    1\n}\n";
    fs::write(dir.join("src/lib.rs"), base_src).unwrap();
    git(&dir, &["add", "."]).unwrap();
    git(&dir, &["commit", "-m", "initial"]).unwrap();

    // Modify lines below line 2: legacy unwrap on line 2 stays hidden, new unwrap on line 7 fires,
    // and exceeding max_prod_file_lines (10) still triggers CORE_LARGE_FILE.
    let edited_src = format!(
        "{base_src}pub fn added(y: Option<i32>) -> i32 {{\n    y.unwrap()\n}}\npub fn a() {{}}\npub fn b() {{}}\npub fn c() {{}}\n"
    );
    fs::write(dir.join("src/lib.rs"), edited_src).unwrap();

    let out = Command::new(bin_path())
        .args([
            "check",
            "--changed-lines",
            "--json",
            "--cwd",
            &dir.to_string_lossy(),
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    let findings = report["findings"].as_array().unwrap();
    assert!(
        !findings
            .iter()
            .any(|f| f["line"] == 2 && f["rule_id"] == "RUST_PROD_UNWRAP"),
        "untouched line 2 should be filtered out: {findings:?}"
    );
    assert!(
        findings
            .iter()
            .any(|f| f["line"] == 8 && f["rule_id"] == "RUST_PROD_UNWRAP"),
        "new unwrap on line 8 should fire: {findings:?}"
    );
    assert!(
        findings.iter().any(|f| f["rule_id"] == "CORE_LARGE_FILE"),
        "file-wide CORE_LARGE_FILE should stay visible on touched file: {findings:?}"
    );

    git(&dir, &["add", "."]).unwrap();
    git(&dir, &["commit", "-m", "second"]).unwrap();

    let base_out = Command::new(bin_path())
        .args([
            "check",
            "--base",
            "HEAD~1",
            "--json",
            "--cwd",
            &dir.to_string_lossy(),
        ])
        .output()
        .unwrap();
    assert_eq!(base_out.status.code(), Some(2));
    let base_report: Value = serde_json::from_slice(&base_out.stdout).unwrap();
    let base_findings = base_report["findings"].as_array().unwrap();
    assert!(
        base_findings
            .iter()
            .any(|f| f["line"] == 8 && f["rule_id"] == "RUST_PROD_UNWRAP"),
        "base HEAD~1 should flag line 8: {base_findings:?}"
    );
    assert!(
        !base_findings
            .iter()
            .any(|f| f["line"] == 2 && f["rule_id"] == "RUST_PROD_UNWRAP"),
        "base HEAD~1 should not flag untouched line 2: {base_findings:?}"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn stop_gate_blocks_new_error_allows_unchanged_and_keeps_repo_clean() {
    let dir = init_git_repo("stop-gate").unwrap();
    let state_dir =
        std::env::temp_dir().join(format!("deslop-sg-e2e-state-{}", std::process::id()));
    let _ = fs::remove_dir_all(&state_dir);

    fs::write(
        dir.join("Cargo.toml"),
        "[package]\nname = \"sg_demo\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    fs::write(dir.join("src/lib.rs"), "pub fn clean() -> i32 { 1 }\n").unwrap();
    git(&dir, &["add", "."]).unwrap();
    git(&dir, &["commit", "-m", "base"]).unwrap();

    let payload = serde_json::json!({
        "session_id": "e2e-session",
        "cwd": dir.to_string_lossy(),
    })
    .to_string();

    // Inactive by default when [gate].stop_gate is absent.
    fs::write(
        dir.join("src/lib.rs"),
        "pub fn clean() -> i32 { 1 }\npub fn bad(x: Option<i32>) -> i32 { x.unwrap() }\n",
    )
    .unwrap();
    let inactive = run_hook_with_stdin(
        &[
            "hook",
            "stop-gate",
            "--state-dir",
            &state_dir.to_string_lossy(),
        ],
        &payload,
    )
    .unwrap();
    assert_eq!(inactive, serde_json::json!({}));

    // Enable [gate].stop_gate = true: round 1 blocks, round 2 with identical findings allows.
    fs::write(dir.join("deslop.toml"), "[gate]\nstop_gate = true\n").unwrap();
    let round1 = run_hook_with_stdin(
        &[
            "hook",
            "stop-gate",
            "--state-dir",
            &state_dir.to_string_lossy(),
        ],
        &payload,
    )
    .unwrap();
    assert_eq!(round1["decision"], "block", "round1: {round1}");
    assert!(
        round1["reason"]
            .as_str()
            .unwrap_or("")
            .contains("RUST_PROD_UNWRAP")
    );

    let round2 = run_hook_with_stdin(
        &[
            "hook",
            "stop-gate",
            "--state-dir",
            &state_dir.to_string_lossy(),
        ],
        &payload,
    )
    .unwrap();
    assert!(
        round2.get("decision").is_none(),
        "round2 must allow: {round2}"
    );
    assert!(round2["systemMessage"].as_str().is_some());

    // Fixing the error returns silent `{}` and leaves no stop-gate state files in git repo.
    fs::write(
        dir.join("src/lib.rs"),
        "pub fn clean() -> i32 { 1 }\npub fn fixed(x: Option<i32>) -> i32 { x.unwrap_or(0) }\n",
    )
    .unwrap();
    let round3 = run_hook_with_stdin(
        &[
            "hook",
            "stop-gate",
            "--state-dir",
            &state_dir.to_string_lossy(),
        ],
        &payload,
    )
    .unwrap();
    assert_eq!(round3, serde_json::json!({}));
    assert!(
        !dir.join(".deslop").exists(),
        "stop-gate must not dirty repo tree"
    );

    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&state_dir);
}
