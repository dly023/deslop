//! Command handlers wiring CLI inputs to `core-*`, `pack-*`, `ai-harness`, and `mcp-server`.

use std::path::Path;

use core_contract::types::{Phase, Status, StrictMode};
use core_receipt::render::{render_check, render_gate_human};
use core_runner::pack::{LanguagePack, ProbeLevel, doctor_checks_to_json, render_doctor_human};
use core_runner::runner::{
    ApplyMode, CheckOptions, GateOptions, ScanScope, run_check, run_doctor, run_gate, run_init,
};
use pack_go::GoPack;
use pack_rust::RustPack;
use pack_ts::TypeScriptPack;
use pack_wire::WirePack;
use serde_json::{Value, json};

use crate::args::{CliOutput, Command, TaintPolicy, parse_args};
use crate::cmd_ai::{handle_ai_crate_context, handle_ai_review_copy, handle_ai_sync};
use crate::cmd_arch::handle_dsm;
use crate::cmd_hook::handle_hook_action;
use crate::cmd_receipt::{handle_inspect, handle_selftest, handle_waive};
use crate::cmd_rust::{handle_deps, handle_timings};
use crate::help::help_text;
use crate::io_out::{write_err, write_out};
use crate::mcp::handle_mcp_action;

/// Dispatches CLI arguments and returns POSIX-style exit code (`0` pass, `1` error, `2` failed check/gate/diff).
#[must_use]
pub(crate) fn dispatch(raw_args: &[String]) -> i32 {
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
            base_rev,
            strict,
            lang,
            format,
        } => handle_check(&root, scope, base_rev, strict, lang, format, &packs),
        Command::Gate {
            root,
            phase,
            strict,
            taint,
            fail_fast,
            lang,
            skip,
            receipt,
            output,
        } => handle_gate(
            &root, phase, strict, taint, fail_fast, lang, skip, receipt, &packs, output,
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
        Command::Dsm { root, output } => handle_dsm(&root, output),
        Command::Timings { root, file, output } => handle_timings(&root, file.as_deref(), output),
        Command::AiSync { out, mode, output } => handle_ai_sync(&out, mode, output),
        Command::AiReviewCopy { output } => handle_ai_review_copy(output),
        Command::AiCrateContext {
            root,
            crate_name,
            mode,
            output,
        } => handle_ai_crate_context(&root, crate_name.as_deref(), mode, output),
        Command::Selftest { keep, output } => handle_selftest(keep, &packs, output),
        Command::Mcp(action) => handle_mcp_action(action, &packs),
        Command::Hook(action) => handle_hook_action(action, &packs),
    }
}

fn handle_doctor(root: &Path, packs: &[&dyn LanguagePack], output: CliOutput) -> i32 {
    let checks = run_doctor(root, packs);
    let has_blocking = checks.iter().any(|c| c.level == ProbeLevel::Blocking);
    if output == CliOutput::Json {
        let val = doctor_checks_to_json(&checks);
        write_out(&format!("{val:#}\n"));
    } else {
        write_out(&render_doctor_human(&checks));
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
                        json!({
                            "path": a.rel_path,
                            "disposition": a.disposition,
                            "purpose": a.purpose,
                        })
                    })
                    .collect();
                let mode_str = match apply {
                    ApplyMode::DryRun => "dry-run",
                    ApplyMode::Apply => "apply",
                };
                let root_obj = json!({ "mode": mode_str, "actions": arr });
                write_out(&format!("{root_obj:#}\n"));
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
    base_rev: Option<String>,
    strict: StrictMode,
    lang: Option<core_contract::types::Lang>,
    format: core_contract::types::OutputFormat,
    packs: &[&dyn LanguagePack],
) -> i32 {
    let mut opts = CheckOptions::default_now();
    opts.scope = scope;
    opts.base_rev = base_rev;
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
    taint: TaintPolicy,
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
                match core_receipt::builder::receipt_to_json(&rep.receipt) {
                    Ok(json) => write_out(&json),
                    Err(err) => {
                        write_err(&format!("Gate failed: {err}\n"));
                        return 1;
                    }
                }
            } else {
                write_out(&render_gate_human(&rep.steps, &rep.receipt));
            }
            let failed = rep.receipt.status == Status::Fail
                || (strict == StrictMode::Strict && rep.receipt.status == Status::Degraded)
                || (strict == StrictMode::Strict && rep.check.summary.warnings > 0)
                || (taint == TaintPolicy::Reject && rep.receipt.tainted);
            if failed { 2 } else { 0 }
        }
        Err(err) => {
            write_err(&format!("Gate failed: {err}\n"));
            1
        }
    }
}
