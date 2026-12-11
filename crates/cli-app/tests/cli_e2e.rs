//! End-to-end CLI tests verifying help output, unknown-flag rejection, checks, waivers, and receipt diffs.

use std::fs;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

static CLI_SEQ: AtomicU64 = AtomicU64::new(0);

fn bin_path() -> &'static str {
    env!("CARGO_BIN_EXE_deslop")
}

fn temp_repo(label: &str) -> std::path::PathBuf {
    let id = CLI_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("deslop-cli-{label}-{}-{id}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    dir
}

#[test]
fn cli_help_and_unknown_flag_rejection() {
    let help = Command::new(bin_path()).arg("--help").output().unwrap();
    assert!(help.status.success());
    let stdout = String::from_utf8_lossy(&help.stdout);
    assert!(stdout.contains("deslop"));
    assert!(stdout.contains("check"));
    assert!(stdout.contains("gate"));

    for sub in [
        "doctor", "init", "check", "gate", "inspect", "deps", "dsm", "timings", "selftest",
    ] {
        let bad = Command::new(bin_path())
            .args([sub, "--definitely-invalid-flag"])
            .output()
            .unwrap();
        assert_eq!(
            bad.status.code(),
            Some(1),
            "expected exit 1 on unknown flag for {sub}"
        );
        let err = String::from_utf8_lossy(&bad.stderr);
        assert!(
            err.contains("--help"),
            "expected helpful hint for {sub}, got: {err}"
        );
    }
}

#[test]
fn cli_check_catches_bad_rust_and_passes_clean_rust() {
    let dir = temp_repo("check");
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(
        dir.join("Cargo.toml"),
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    fs::write(
        dir.join("src/main.rs"),
        "fn main() { let _x = Some(1).unwrap(); }\n",
    )
    .unwrap();

    let bad = Command::new(bin_path())
        .args(["check", "--cwd", &dir.to_string_lossy()])
        .output()
        .unwrap();
    assert_eq!(bad.status.code(), Some(2));
    let out = String::from_utf8_lossy(&bad.stdout);
    assert!(out.contains("RUST_PROD_UNWRAP"));
    assert!(out.contains("What:"));
    assert!(out.contains("Why :"));
    assert!(out.contains("Fix :"));

    fs::write(
        dir.join("src/main.rs"),
        "fn main() { let _x = Some(1).unwrap_or(0); }\n",
    )
    .unwrap();
    let good = Command::new(bin_path())
        .args(["check", "--strict", "--cwd", &dir.to_string_lossy()])
        .output()
        .unwrap();
    assert_eq!(
        good.status.code(),
        Some(0),
        "stdout: {}",
        String::from_utf8_lossy(&good.stdout)
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cli_waive_validation_and_inspect_diff_regression() {
    let dir = temp_repo("waive-diff");
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(dir.join("Cargo.toml"), "[package]\nname = \"demo\"\n").unwrap();
    fs::write(dir.join("src/main.rs"), "fn main() {}\n").unwrap();

    let trivial_short = Command::new(bin_path())
        .args([
            "waive",
            "RUST_PROD_UNWRAP",
            "--reason",
            "fix",
            "--cwd",
            &dir.to_string_lossy(),
        ])
        .output()
        .unwrap();
    assert_eq!(trivial_short.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&trivial_short.stderr).contains("too short"));

    let trivial_placeholder = Command::new(bin_path())
        .args([
            "waive",
            "RUST_PROD_UNWRAP",
            "--reason",
            "temporary workaround",
            "--cwd",
            &dir.to_string_lossy(),
        ])
        .output()
        .unwrap();
    assert_eq!(trivial_placeholder.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&trivial_placeholder.stderr).contains("placeholder"));

    let base_out = Command::new(bin_path())
        .args([
            "gate",
            "--phase",
            "pre-commit",
            "--receipt",
            "base.json",
            "--cwd",
            &dir.to_string_lossy(),
        ])
        .output()
        .unwrap();
    assert_eq!(base_out.status.code(), Some(0));

    let ok_waive = Command::new(bin_path())
        .args([
            "waive",
            "RUST_CLONE_DENSITY",
            "--reason",
            "Parser state cloning retained temporarily until borrow refactor completes",
            "--cwd",
            &dir.to_string_lossy(),
        ])
        .output()
        .unwrap();
    assert_eq!(ok_waive.status.code(), Some(0));

    let head_out = Command::new(bin_path())
        .args([
            "gate",
            "--phase",
            "pre-commit",
            "--skip",
            "static_audit",
            "--receipt",
            "head.json",
            "--cwd",
            &dir.to_string_lossy(),
        ])
        .output()
        .unwrap();
    assert_eq!(head_out.status.code(), Some(0));

    let diff_out = Command::new(bin_path())
        .args([
            "inspect",
            "--diff",
            "base.json",
            "head.json",
            "--cwd",
            &dir.to_string_lossy(),
        ])
        .output()
        .unwrap();
    assert_eq!(diff_out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&diff_out.stdout).contains("REGRESSION DETECTED"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cli_supports_go_ts_and_wire_packs_end_to_end() {
    let dir = temp_repo("polyglot");
    fs::create_dir_all(dir.join("pkg")).unwrap();
    fs::create_dir_all(dir.join("web")).unwrap();
    fs::write(dir.join("go.mod"), "module example.com/poly\n").unwrap();
    fs::write(dir.join("package.json"), "{}\n").unwrap();
    fs::write(
        dir.join("pkg/lib.go"),
        "package pkg\nfunc Bad() { _ = save() }\n",
    )
    .unwrap();
    fs::write(
        dir.join("web/app.ts"),
        "export function x(v: any) { source.addEventListener(\"dead_topic\", () => {}); return v; }\n",
    )
    .unwrap();

    let go_out = Command::new(bin_path())
        .args(["check", "--lang", "go", "--cwd", &dir.to_string_lossy()])
        .output()
        .unwrap();
    assert_eq!(go_out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&go_out.stdout).contains("GO_IGNORED_ERROR"));

    let ts_out = Command::new(bin_path())
        .args(["check", "--lang", "ts", "--cwd", &dir.to_string_lossy()])
        .output()
        .unwrap();
    assert_eq!(ts_out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&ts_out.stdout).contains("TS_EXPLICIT_ANY"));

    let wire_out = Command::new(bin_path())
        .args([
            "check",
            "--lang",
            "wire",
            "--strict",
            "--cwd",
            &dir.to_string_lossy(),
        ])
        .output()
        .unwrap();
    assert_eq!(wire_out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&wire_out.stdout).contains("WIRE_ORPHAN_EVENT_TOPIC"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cli_ai_sync_check_and_review_copy_work_end_to_end() {
    let dir = temp_repo("ai-sync");
    fs::create_dir_all(&dir).unwrap();

    let sync_out = Command::new(bin_path())
        .args(["ai", "sync", "--out", &dir.to_string_lossy()])
        .output()
        .unwrap();
    assert_eq!(sync_out.status.code(), Some(0));

    let check_ok = Command::new(bin_path())
        .args(["ai", "sync", "--check", "--out", &dir.to_string_lossy()])
        .output()
        .unwrap();
    assert_eq!(check_ok.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&check_ok.stdout).contains("OK:"));

    fs::write(dir.join("plugin.json"), "{}").unwrap();
    let check_drift = Command::new(bin_path())
        .args(["ai", "sync", "--check", "--out", &dir.to_string_lossy()])
        .output()
        .unwrap();
    assert_eq!(check_drift.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&check_drift.stdout).contains("DRIFT DETECTED"));

    let packet = Command::new(bin_path())
        .args(["ai", "review-copy"])
        .output()
        .unwrap();
    assert_eq!(packet.status.code(), Some(0));
    let pkt = String::from_utf8_lossy(&packet.stdout);
    assert!(pkt.contains("RUST_PROD_UNWRAP"));
    assert!(pkt.contains("GO_IGNORED_ERROR"));
    assert!(pkt.contains("TS_EXPLICIT_ANY"));
    assert!(pkt.contains("WIRE_EXHAUSTIVE_DESTRUCTURE"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cli_validation_and_deps_tls_regression_guards() {
    let bad_phase = Command::new(bin_path())
        .args(["gate", "--phase", "init"])
        .output()
        .unwrap();
    assert_eq!(bad_phase.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&bad_phase.stderr).contains("pre-commit"));

    let bad_inspect = Command::new(bin_path())
        .args(["inspect", "a.json", "b.json"])
        .output()
        .unwrap();
    assert_eq!(bad_inspect.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&bad_inspect.stderr).contains("--diff"));

    let dir = temp_repo("deps-tls");
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("Cargo.lock"),
        "version = 3\n\n[[package]]\nname = \"openssl-sys\"\nversion = \"0.9.102\"\n",
    )
    .unwrap();
    let deps = Command::new(bin_path())
        .args(["deps", "--json", "--cwd", &dir.to_string_lossy()])
        .output()
        .unwrap();
    assert_eq!(deps.status.code(), Some(0));
    let out = String::from_utf8_lossy(&deps.stdout);
    assert!(out.contains("native_tls_crates"));
    assert!(out.contains("openssl-sys"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cli_selftest_crate_context_and_mcp_setup() {
    let selftest = Command::new(bin_path())
        .args(["selftest", "--json"])
        .output()
        .unwrap();
    assert_eq!(selftest.status.code(), Some(0));
    let st_out = String::from_utf8_lossy(&selftest.stdout);
    assert!(st_out.contains("\"passed\": true"));
    assert!(st_out.contains("RUST_POISON_INTO_INNER"));
    assert!(st_out.contains("receipt-test-shrink-regression"));

    let dir = temp_repo("crate-ctx");
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(
        dir.join("Cargo.toml"),
        "[package]\nname = \"svc\"\nedition = \"2024\"\n[dependencies]\ntokio = { version = \"1\", features = [\"sync\"] }\n",
    )
    .unwrap();
    fs::write(dir.join("src/main.rs"), "fn main() {}\n").unwrap();
    fs::write(
        dir.join("src/lib.rs"),
        "//! Service crate docs.\npub fn serve_requests(port: u16) -> u16 { port }\n",
    )
    .unwrap();

    let ctx = Command::new(bin_path())
        .args([
            "ai",
            "crate-context",
            "--cwd",
            &dir.to_string_lossy(),
            "--write",
        ])
        .output()
        .unwrap();
    assert_eq!(ctx.status.code(), Some(0));
    let ctx_out = String::from_utf8_lossy(&ctx.stdout);
    assert!(ctx_out.contains("Project Crate Context"));
    assert!(ctx_out.contains("tokio"));
    assert!(dir.join(".deslop/crate-context.md").is_file());

    let api_inspect = Command::new(bin_path())
        .args([
            "ai",
            "crate-context",
            "--cwd",
            &dir.to_string_lossy(),
            "--crate",
            "svc",
        ])
        .output()
        .unwrap();
    assert_eq!(api_inspect.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&api_inspect.stdout).contains("pub fn serve_requests"));

    let mcp_print = Command::new(bin_path())
        .args(["mcp", "print", "--client", "all"])
        .output()
        .unwrap();
    assert_eq!(mcp_print.status.code(), Some(0));
    let mp_out = String::from_utf8_lossy(&mcp_print.stdout);
    assert!(mp_out.contains("\"mcpServers\""));
    assert!(mp_out.contains("[mcp_servers.deslop]"));

    let mcp_dry = Command::new(bin_path())
        .args(["mcp", "install", "--provider", "all", "--dry-run", "--json"])
        .output()
        .unwrap();
    assert_eq!(mcp_dry.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&mcp_dry.stdout).contains("dry-run"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cli_dsm_reports_strictly_lower_triangular_workspace() {
    let repo_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    let dsm = Command::new(bin_path())
        .args(["dsm", "--json", "--cwd", &repo_root.to_string_lossy()])
        .output()
        .unwrap();
    assert_eq!(
        dsm.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&dsm.stderr)
    );
    let out = String::from_utf8_lossy(&dsm.stdout);
    assert!(out.contains("\"upper_violations\": []"), "got: {out}");
    assert!(out.contains("core-contract"), "got: {out}");
}

#[test]
fn cli_gate_require_untainted_rejects_dirty_tree_and_passes_clean_tree() {
    let dir = temp_repo("gate-untainted");
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(
        dir.join("Cargo.toml"),
        "[package]\nname = \"clean_gate\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    fs::write(dir.join("src/lib.rs"), "pub fn ok() -> i32 { 1 }\n").unwrap();

    for args in [
        ["init"].as_slice(),
        &["config", "user.email", "test@example.com"],
        &["config", "user.name", "Test"],
        &["add", "."],
        &["commit", "-m", "init"],
    ] {
        let ok = Command::new("git")
            .args(args)
            .current_dir(&dir)
            .status()
            .unwrap();
        assert!(ok.success(), "git {args:?} failed");
    }

    let clean_gate = Command::new(bin_path())
        .args([
            "gate",
            "--phase",
            "pre-commit",
            "--strict",
            "--require-untainted",
            "--cwd",
            &dir.to_string_lossy(),
        ])
        .output()
        .unwrap();
    assert_eq!(
        clean_gate.status.code(),
        Some(0),
        "expected clean tree pass, stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&clean_gate.stdout),
        String::from_utf8_lossy(&clean_gate.stderr)
    );

    fs::write(dir.join("src/lib.rs"), "pub fn ok() -> i32 { 2 }\n").unwrap();
    let dirty_gate = Command::new(bin_path())
        .args([
            "gate",
            "--phase",
            "pre-commit",
            "--strict",
            "--require-untainted",
            "--cwd",
            &dir.to_string_lossy(),
        ])
        .output()
        .unwrap();
    assert_eq!(
        dirty_gate.status.code(),
        Some(2),
        "expected dirty tree exit 2, stdout:\n{}",
        String::from_utf8_lossy(&dirty_gate.stdout)
    );
    assert!(
        String::from_utf8_lossy(&dirty_gate.stdout).contains("TAINTED"),
        "expected TAINTED in stdout"
    );

    let _ = fs::remove_dir_all(&dir);
}
