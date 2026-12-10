//! CLI handlers for receipt inspection, human waivers, and live `selftest` probes.

use std::fs;
use std::path::Path;

use core_contract::json::{JsonStyle, to_json_string};
use core_ratchet::waiver::{record_project_waiver, waiver_to_json_value};
use core_receipt::builder::receipt_from_json;
use core_receipt::diff::{diff_receipts, diff_to_json};
use core_receipt::render::{render_diff_human, render_receipt_human};
use core_runner::pack::LanguagePack;
use core_runner::selftest::{SelftestKeepMode, run_selftest};

use crate::args::CliOutput;
use crate::io_out::{write_err, write_out};

pub(crate) fn handle_inspect(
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

pub(crate) fn handle_waive(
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
                write_out(&to_json_string(
                    &waiver_to_json_value(&entry),
                    JsonStyle::Pretty,
                ));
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

pub(crate) fn handle_selftest(
    mode: SelftestKeepMode,
    packs: &[&dyn LanguagePack],
    output: CliOutput,
) -> i32 {
    let rep = run_selftest(packs, mode);
    if output == CliOutput::Json {
        write_out(&to_json_string(&rep.to_json_value(), JsonStyle::Pretty));
    } else {
        write_out(&rep.render_human());
    }
    if rep.passed { 0 } else { 2 }
}
