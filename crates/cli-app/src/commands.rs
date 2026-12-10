//! Command handlers wiring CLI inputs to `core-*`, `pack-*`, `ai-harness`, and `mcp-server`.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use core_contract::json::{JsonStyle, Value, int_from_usize, to_json_string};
use core_contract::types::{Phase, Status, StrictMode};
use core_ratchet::waiver::record_project_waiver;
use core_receipt::builder::receipt_from_json;
use core_receipt::diff::{diff_receipts, diff_to_json};
use core_receipt::render::{
    render_check, render_diff_human, render_gate_human, render_receipt_human,
};
use core_runner::pack::{LanguagePack, ProbeLevel};
use core_runner::runner::{
    ApplyMode, CheckOptions, GateOptions, ScanScope, run_check, run_doctor, run_gate, run_init,
};
use pack_go::GoPack;
use pack_rust::RustPack;
use pack_rust::deps::analyze_cargo_lock;
use pack_rust::timings::analyze_build_timings;
use pack_ts::TypeScriptPack;
use pack_wire::WirePack;

use crate::args::{CliOutput, Command, parse_args};
use crate::commands_ai::{handle_ai_review_copy, handle_ai_sync, handle_mcp};
use crate::help::help_text;
use crate::io_out::{write_err, write_out};

/// Dispatches CLI arguments and returns POSIX-style exit code (`0` pass, `1` error, `2` failed check/gate/diff).
#[must_use]
pub fn dispatch(raw_args: &[String]) -> i32 {
    let cmd = match parse_args(raw_args) {
        Ok(c) => c,
        Err(msg) => {
            write_err(&format!("Error: {msg}\n"));
            return 1;
        }
    };

    let rust_pack = RustPack;
    let go_pack = GoPack;
    let ts_pack = TypeScriptPack;
    let wire_pack = WirePack;
    let packs: [&dyn LanguagePack; 4] = [&rust_pack, &go_pack, &ts_pack, &wire_pack];

    match cmd {
        Command::Help(topic) => {
            write_out(help_text(topic.as_deref()));
            0
        }
        Command::Doctor { root, output } => handle_doctor(&root, &packs, output),
        Command::Init {
            root,
            apply,
            output,
        } => handle_init(&root, apply, &packs, output),
        Command::Check {
            root,
            scope,
            strict,
            lang,
            format,
        } => handle_check(&root, scope, strict, lang, format, &packs),
        Command::Gate {
            root,
            phase,
            strict,
            fail_fast,
            lang,
            skip,
            receipt,
            output,
        } => handle_gate(
            &root, phase, strict, fail_fast, lang, skip, receipt, &packs, output,
        ),
        Command::Inspect {
            root,
            receipt,
            diff,
            output,
        } => handle_inspect(&root, &receipt, diff.as_ref(), output),
        Command::Waive {
            root,
            rule,
            reason,
            file,
            expires_on,
            output,
        } => handle_waive(
            &root,
            &rule,
            &reason,
            file.as_deref(),
            expires_on.as_deref(),
            &packs,
            output,
        ),
        Command::Deps { root, output } => handle_deps(&root, output),
        Command::Timings { root, file, output } => handle_timings(&root, file.as_deref(), output),
        Command::AiSync { out, mode, output } => handle_ai_sync(&out, mode, output),
        Command::AiReviewCopy { output } => handle_ai_review_copy(output),
        Command::Mcp => handle_mcp(),
    }
}

fn handle_doctor(root: &Path, packs: &[&dyn LanguagePack], output: CliOutput) -> i32 {
    let checks = run_doctor(root, packs);
    let has_blocking = checks.iter().any(|c| c.level == ProbeLevel::Blocking);
    if output == CliOutput::Json {
        let items: Vec<Value> = checks
            .into_iter()
            .map(|c| {
                let mut m = BTreeMap::new();
                m.insert("name".to_string(), Value::Str(c.name));
                let lvl = match c.level {
                    ProbeLevel::Healthy => "healthy",
                    ProbeLevel::Degraded => "degraded",
                    ProbeLevel::Blocking => "blocking",
                };
                m.insert("level".to_string(), Value::Str(lvl.to_string()));
                m.insert("observation".to_string(), Value::Str(c.observation));
                m.insert("action".to_string(), Value::Str(c.action));
                Value::Object(m)
            })
            .collect();
        let mut obj = BTreeMap::new();
        obj.insert("blocking".to_string(), Value::Bool(has_blocking));
        obj.insert("checks".to_string(), Value::Array(items));
        write_out(&to_json_string(&Value::Object(obj), JsonStyle::Pretty));
    } else {
        write_out("=== Environment Doctor ===\n");
        for c in &checks {
            let tag = match c.level {
                ProbeLevel::Healthy => "OK      ",
                ProbeLevel::Degraded => "OPTIONAL",
                ProbeLevel::Blocking => "BLOCKING",
            };
            write_out(&format!("  [{tag}] {:<16} {}\n", c.name, c.observation));
            if !c.action.is_empty() {
                write_out(&format!("             Action: {}\n", c.action));
            }
        }
    }
    if has_blocking { 2 } else { 0 }
}

fn handle_init(
    root: &Path,
    apply: ApplyMode,
    packs: &[&dyn LanguagePack],
    output: CliOutput,
) -> i32 {
    match run_init(root, apply, packs) {
        Ok(actions) => {
            if output == CliOutput::Json {
                let arr: Vec<Value> = actions
                    .into_iter()
                    .map(|a| {
                        let mut m = BTreeMap::new();
                        m.insert("path".to_string(), Value::Str(a.rel_path));
                        m.insert("disposition".to_string(), Value::Str(a.disposition));
                        m.insert("purpose".to_string(), Value::Str(a.purpose));
                        Value::Object(m)
                    })
                    .collect();
                let mut root_obj = BTreeMap::new();
                root_obj.insert(
                    "mode".to_string(),
                    Value::Str(match apply {
                        ApplyMode::DryRun => "dry-run".to_string(),
                        ApplyMode::Apply => "apply".to_string(),
                    }),
                );
                root_obj.insert("actions".to_string(), Value::Array(arr));
                write_out(&to_json_string(&Value::Object(root_obj), JsonStyle::Pretty));
            } else {
                let heading = match apply {
                    ApplyMode::DryRun => {
                        "=== Init Plan (dry-run preview; pass `--apply` to write files) ===\n"
                    }
                    ApplyMode::Apply => "=== Init Applied ===\n",
                };
                write_out(heading);
                for a in &actions {
                    write_out(&format!(
                        "  [{:<6}] {:<30} — {}\n",
                        a.disposition, a.rel_path, a.purpose
                    ));
                }
            }
            0
        }
        Err(err) => {
            write_err(&format!("Init failed: {err}\n"));
            1
        }
    }
}

fn handle_check(
    root: &Path,
    scope: ScanScope,
    strict: StrictMode,
    lang: Option<core_contract::types::Lang>,
    format: core_contract::types::OutputFormat,
    packs: &[&dyn LanguagePack],
) -> i32 {
    let mut opts = CheckOptions::default_now();
    opts.scope = scope;
    opts.lang_filter = lang;
    match run_check(root, &opts, packs) {
        Ok(rep) => {
            write_out(&render_check(&rep.findings, &rep.summary, format));
            if rep.summary.errors > 0 || (strict == StrictMode::Strict && rep.summary.warnings > 0)
            {
                2
            } else {
                0
            }
        }
        Err(err) => {
            write_err(&format!("Check failed: {err}\n"));
            1
        }
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "CLI dispatch forwards already-parsed Command fields cleanly"
)]
fn handle_gate(
    root: &Path,
    phase: Phase,
    strict: StrictMode,
    fail_fast: core_runner::pack::FailFastMode,
    lang: Option<core_contract::types::Lang>,
    skip: Vec<String>,
    receipt: Option<String>,
    packs: &[&dyn LanguagePack],
    output: CliOutput,
) -> i32 {
    let mut opts = GateOptions::default_now(phase);
    opts.lang_filter = lang;
    opts.skip_steps = skip;
    opts.fail_fast = fail_fast;
    opts.receipt_path = receipt;
    match run_gate(root, opts, packs) {
        Ok(rep) => {
            if output == CliOutput::Json {
                write_out(&core_receipt::builder::receipt_to_json(&rep.receipt));
            } else {
                write_out(&render_gate_human(&rep.steps, &rep.receipt));
            }
            let failed = rep.receipt.status == Status::Fail
                || (strict == StrictMode::Strict && rep.receipt.status == Status::Degraded)
                || (strict == StrictMode::Strict && rep.check.summary.warnings > 0);
            if failed { 2 } else { 0 }
        }
        Err(err) => {
            write_err(&format!("Gate failed: {err}\n"));
            1
        }
    }
}

fn handle_inspect(
    root: &Path,
    receipt_rel: &Path,
    diff: Option<&(std::path::PathBuf, std::path::PathBuf)>,
    output: CliOutput,
) -> i32 {
    if let Some((base_rel, head_rel)) = diff {
        let base = match read_receipt(&root.join(base_rel), "base receipt") {
            Ok(r) => r,
            Err(msg) => {
                write_err(&msg);
                return 1;
            }
        };
        let head = match read_receipt(&root.join(head_rel), "head receipt") {
            Ok(r) => r,
            Err(msg) => {
                write_err(&msg);
                return 1;
            }
        };
        let result = diff_receipts(&base, &head);
        if output == CliOutput::Json {
            write_out(&diff_to_json(&result));
        } else {
            write_out(&render_diff_human(&result));
        }
        return if result.regressed { 2 } else { 0 };
    }

    let path = root.join(receipt_rel);
    let raw = match fs::read_to_string(&path) {
        Ok(s) => s,
        Err(e) => {
            write_err(&format!(
                "Could not read receipt '{}': {e}. Run `deslop gate --receipt` first.\n",
                path.display()
            ));
            return 1;
        }
    };
    let receipt = match receipt_from_json(&raw) {
        Ok(r) => r,
        Err(e) => {
            write_err(&format!(
                "Malformed receipt: {e} Generate a valid receipt with `deslop gate --receipt <path>`.\n"
            ));
            return 1;
        }
    };
    if output == CliOutput::Json {
        write_out(&raw);
    } else {
        write_out(&render_receipt_human(&receipt));
    }
    0
}

fn read_receipt(
    path: &Path,
    label: &str,
) -> Result<core_contract::types::VerificationReceipt, String> {
    let raw = fs::read_to_string(path).map_err(|e| {
        format!(
            "Could not read {label} '{}': {e}. Generate a valid receipt with `deslop gate --receipt <path>`.\n",
            path.display()
        )
    })?;
    receipt_from_json(&raw).map_err(|e| {
        format!(
            "Invalid {label}: {e} Generate a valid receipt with `deslop gate --receipt <path>`.\n"
        )
    })
}

fn handle_waive(
    root: &Path,
    rule: &str,
    reason: &str,
    file: Option<&str>,
    expires_on: Option<&str>,
    packs: &[&dyn LanguagePack],
    output: CliOutput,
) -> i32 {
    let known_core = core_scanner::rules::CORE_RULES.iter().any(|r| r.id == rule);
    let known_pack = packs.iter().any(|p| p.rules().iter().any(|r| r.id == rule));
    if !known_core && !known_pack {
        write_err(&format!(
            "Unknown rule '{rule}'. Run `deslop check` to see exact rule IDs emitted for your codebase.\n"
        ));
        return 1;
    }

    match record_project_waiver(root, rule, reason, file, expires_on) {
        Ok(entry) => {
            if output == CliOutput::Json {
                let mut m = BTreeMap::new();
                m.insert("rule".to_string(), Value::Str(entry.rule));
                m.insert("reason".to_string(), Value::Str(entry.reason));
                if let Some(f) = entry.file {
                    m.insert("file".to_string(), Value::Str(f));
                }
                m.insert("added_at".to_string(), Value::Str(entry.added_at));
                if let Some(exp) = entry.expires_on {
                    m.insert("expires_on".to_string(), Value::Str(exp));
                }
                write_out(&to_json_string(&Value::Object(m), JsonStyle::Pretty));
            } else {
                write_out(&format!(
                    "Recorded waiver for '{}' in .deslop/waivers.json.\nNote: active waivers mark verification receipts TAINTED until resolved.\n",
                    entry.rule
                ));
            }
            0
        }
        Err(err) => {
            write_err(&format!("Waive rejected: {err}\n"));
            1
        }
    }
}

fn handle_deps(root: &Path, output: CliOutput) -> i32 {
    match analyze_cargo_lock(root) {
        Ok(rep) => {
            if output == CliOutput::Json {
                let mut dups = BTreeMap::new();
                for (name, vers) in rep.duplicate_crates {
                    dups.insert(
                        name,
                        Value::Array(vers.into_iter().map(Value::Str).collect()),
                    );
                }
                let tls: Vec<Value> = rep
                    .native_tls_crates
                    .into_iter()
                    .map(|(name, version)| {
                        let mut m = BTreeMap::new();
                        m.insert("name".to_string(), Value::Str(name));
                        m.insert("version".to_string(), Value::Str(version));
                        Value::Object(m)
                    })
                    .collect();
                let mut obj = BTreeMap::new();
                obj.insert(
                    "total_packages".to_string(),
                    int_from_usize(rep.total_packages),
                );
                obj.insert("duplicate_crates".to_string(), Value::Object(dups));
                obj.insert("native_tls_crates".to_string(), Value::Array(tls));
                write_out(&to_json_string(&Value::Object(obj), JsonStyle::Pretty));
            } else {
                write_out(&format!(
                    "=== Cargo.lock Dependency Audit ({} packages) ===\n",
                    rep.total_packages
                ));
                if rep.duplicate_crates.is_empty() {
                    write_out("  Duplicate versions: none\n");
                } else {
                    for (name, vers) in &rep.duplicate_crates {
                        write_out(&format!("  [DUP] {name}: {}\n", vers.join(", ")));
                    }
                }
                for (name, ver) in &rep.native_tls_crates {
                    write_out(&format!(
                        "  [TLS] {name} {ver} (native C TLS/OpenSSL dependency)\n"
                    ));
                }
            }
            0
        }
        Err(err) => {
            write_err(&format!("Deps check failed: {err}\n"));
            1
        }
    }
}

fn handle_timings(root: &Path, file: Option<&Path>, output: CliOutput) -> i32 {
    match analyze_build_timings(root, file) {
        Ok(rep) => {
            if output == CliOutput::Json {
                let units: Vec<Value> = rep
                    .slowest_units
                    .into_iter()
                    .map(|u| {
                        let mut m = BTreeMap::new();
                        m.insert("name".to_string(), Value::Str(u.name));
                        m.insert("target".to_string(), Value::Str(u.target));
                        m.insert(
                            "duration_ms".to_string(),
                            Value::Int(i64::try_from(u.duration_ms).unwrap_or(i64::MAX)),
                        );
                        m.insert(
                            "is_duplicate_in_lock".to_string(),
                            Value::Bool(u.is_duplicate_in_lock),
                        );
                        Value::Object(m)
                    })
                    .collect();
                let mut obj = BTreeMap::new();
                obj.insert("source_file".to_string(), Value::Str(rep.source_file));
                obj.insert("slowest_units".to_string(), Value::Array(units));
                write_out(&to_json_string(&Value::Object(obj), JsonStyle::Pretty));
            } else {
                write_out(&format!(
                    "=== Slowest Build Units ({}) ===\n",
                    rep.source_file
                ));
                for u in &rep.slowest_units {
                    let dup_note = if u.is_duplicate_in_lock {
                        " [DUPLICATE IN Cargo.lock]"
                    } else {
                        ""
                    };
                    write_out(&format!(
                        "  {:>6} ms  {:<28} ({}){dup_note}\n",
                        u.duration_ms, u.name, u.target
                    ));
                }
            }
            0
        }
        Err(err) => {
            write_err(&format!("Timings failed: {err}\n"));
            1
        }
    }
}
