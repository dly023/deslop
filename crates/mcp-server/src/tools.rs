//! MCP tool catalog (`tools/list`) and handlers (`tools/call`) delegating directly to core crates.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use ai_harness::review_packet::build_copy_review_packet;
use ai_harness::sync::{SyncMode, sync_harnesses};
use core_contract::json::{JsonStyle, Value, int_from_usize, parse_json, to_json_string};
use core_contract::types::{Lang, OutputFormat, Phase, Status};
use core_receipt::builder::{receipt_from_json, receipt_to_json};
use core_receipt::diff::{diff_receipts, diff_to_json};
use core_receipt::render::{
    render_check, render_diff_human, render_gate_human, render_receipt_human,
};
use core_runner::pack::{LanguagePack, ProbeLevel, doctor_checks_to_json, render_doctor_human};
use core_runner::runner::{CheckOptions, GateOptions, ScanScope, run_check, run_doctor, run_gate};
use core_runner::selftest::{SelftestKeepMode, run_selftest};
use pack_go::GoPack;
use pack_rust::RustPack;
use pack_rust::crate_context::{build_crate_context, inspect_crate_surface, write_crate_context};
use pack_rust::deps::analyze_cargo_lock;
use pack_ts::TypeScriptPack;
use pack_wire::WirePack;

const DEFAULT_MAX_FINDINGS: usize = 50;

/// Normalized result returned to MCP clients.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolCallResult {
    /// Human or JSON payload delivered inside `content[0].text`.
    pub text: String,
    /// True when verification failed, arguments were invalid, or command execution failed.
    pub is_error: bool,
    /// Optional machine-readable `structuredContent` matching tool `outputSchema`.
    pub structured: Option<Value>,
}

/// Executes an MCP tool call by name.
#[must_use]
pub fn execute_tool(
    name: &str,
    args: Option<&BTreeMap<String, Value>>,
    cli_helps: &[(&str, &str)],
) -> ToolCallResult {
    let root = args
        .and_then(|m| m.get("cwd"))
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map_or_else(|| PathBuf::from("."), PathBuf::from);

    let rust = RustPack;
    let go = GoPack;
    let ts = TypeScriptPack;
    let wire = WirePack;
    let packs: [&dyn LanguagePack; 4] = [&rust, &go, &ts, &wire];

    match name {
        "deslop_doctor" => run_doctor_tool(&root, &packs),
        "deslop_check" => run_check_tool(&root, args, &packs),
        "deslop_gate" => run_gate_tool(&root, args, &packs),
        "deslop_inspect" => run_inspect_tool(&root, args),
        "deslop_waive" => ToolCallResult {
            text: "Waivers are a human-only governance decision and cannot be recorded via MCP. Ask the operator to review the finding and run `deslop waive <RULE_ID> --reason \"<invariant>\"` in the CLI.".to_string(),
            is_error: true,
            structured: None,
        },
        "deslop_deps" => run_deps_tool(&root),
        "deslop_ai_sync" => run_ai_sync_tool(&root, args),
        "deslop_review_copy" => run_review_copy_tool(cli_helps),
        "deslop_selftest" => run_selftest_tool(args, &packs),
        "deslop_crate_context" => run_crate_context_tool(&root, args),
        other => ToolCallResult {
            text: format!("Unknown MCP tool '{other}'. Call `tools/list` to inspect valid tools."),
            is_error: true,
            structured: None,
        },
    }
}

fn run_doctor_tool(root: &Path, packs: &[&dyn LanguagePack]) -> ToolCallResult {
    let checks = run_doctor(root, packs);
    let blocking = checks.iter().any(|c| c.level == ProbeLevel::Blocking);
    ToolCallResult {
        text: render_doctor_human(&checks),
        is_error: blocking,
        structured: Some(doctor_checks_to_json(&checks)),
    }
}

fn run_check_tool(
    root: &Path,
    args: Option<&BTreeMap<String, Value>>,
    packs: &[&dyn LanguagePack],
) -> ToolCallResult {
    let changed = bool_arg(args, "changed");
    let strict = bool_arg(args, "strict");
    let summary_only = bool_arg(args, "summary_only");
    let max_findings = args
        .and_then(|m| m.get("max_findings"))
        .and_then(|v| match v {
            Value::Int(n) if *n >= 0 => usize::try_from(*n).ok(),
            _ => None,
        })
        .unwrap_or(DEFAULT_MAX_FINDINGS);

    let lang = match parse_opt_lang(args) {
        Ok(l) => l,
        Err(msg) => return err_result(msg),
    };

    let mut opts = CheckOptions::default_now();
    opts.scope = if changed {
        ScanScope::ChangedOnly
    } else {
        ScanScope::FullRepo
    };
    opts.lang_filter = lang;

    match run_check(root, &opts, packs) {
        Ok(rep) => {
            let failed = rep.summary.errors > 0 || (strict && rep.summary.warnings > 0);
            let total_findings = rep.findings.len();
            let shown_slice = if summary_only {
                &rep.findings[..0]
            } else {
                &rep.findings[..max_findings.min(total_findings)]
            };
            let truncated = !summary_only && total_findings > shown_slice.len();

            let mut text = if summary_only {
                format!(
                    "Summary: {} error(s), {} warning(s), {} waived across {} files (score {}/100, {} ms).",
                    rep.summary.errors,
                    rep.summary.warnings,
                    rep.summary.waived_count,
                    rep.summary.files_scanned,
                    rep.summary.score,
                    rep.summary.duration_ms
                )
            } else {
                render_check(shown_slice, &rep.summary, OutputFormat::Human)
            };
            if truncated {
                text.push_str(&format!(
                    "\n[truncated: showing {} of {} findings; pass `changed: true`, `lang`, or a higher `max_findings` to inspect the rest]",
                    shown_slice.len(),
                    total_findings
                ));
            }

            let finding_vals: Vec<Value> = shown_slice
                .iter()
                .map(|f| {
                    let mut m = BTreeMap::new();
                    m.insert("rule_id".to_string(), Value::Str(f.rule_id.clone()));
                    m.insert(
                        "severity".to_string(),
                        Value::Str(f.severity.as_str().to_string()),
                    );
                    m.insert("file".to_string(), Value::Str(f.file.clone()));
                    m.insert("line".to_string(), int_from_usize(f.line));
                    m.insert("what".to_string(), Value::Str(f.what.clone()));
                    m.insert("fix".to_string(), Value::Str(f.fix.clone()));
                    Value::Object(m)
                })
                .collect();

            let mut structured = BTreeMap::new();
            structured.insert(
                "files_scanned".to_string(),
                int_from_usize(rep.summary.files_scanned),
            );
            structured.insert("errors".to_string(), int_from_usize(rep.summary.errors));
            structured.insert("warnings".to_string(), int_from_usize(rep.summary.warnings));
            structured.insert(
                "waived_count".to_string(),
                int_from_usize(rep.summary.waived_count),
            );
            structured.insert(
                "score".to_string(),
                Value::Int(i64::from(rep.summary.score)),
            );
            structured.insert("total_findings".to_string(), int_from_usize(total_findings));
            structured.insert(
                "shown_findings".to_string(),
                int_from_usize(shown_slice.len()),
            );
            structured.insert("truncated".to_string(), Value::Bool(truncated));
            structured.insert("findings".to_string(), Value::Array(finding_vals));

            ToolCallResult {
                text,
                is_error: failed,
                structured: Some(Value::Object(structured)),
            }
        }
        Err(err) => err_result(format!("Check failed: {err}")),
    }
}

fn run_gate_tool(
    root: &Path,
    args: Option<&BTreeMap<String, Value>>,
    packs: &[&dyn LanguagePack],
) -> ToolCallResult {
    let phase = match str_arg(args, "phase") {
        Some(raw) => match Phase::parse(raw) {
            Some(Phase::Init) | None => {
                return err_result(format!(
                    "Unknown or unsupported phase '{raw}' for `deslop_gate`. Expected: pre-commit, post-build, or pre-pr. (Use `deslop_doctor` for toolchain diagnostics.)"
                ));
            }
            Some(p) => p,
        },
        None => Phase::PostBuild,
    };
    let strict = bool_arg(args, "strict");
    let lang = match parse_opt_lang(args) {
        Ok(l) => l,
        Err(msg) => return err_result(msg),
    };
    let receipt = str_arg(args, "receipt").map(ToString::to_string);

    let mut opts = GateOptions::default_now(phase);
    opts.lang_filter = lang;
    opts.receipt_path = receipt;
    match run_gate(root, opts, packs) {
        Ok(rep) => {
            let failed = rep.receipt.status == Status::Fail
                || (strict && rep.receipt.status == Status::Degraded)
                || (strict && rep.receipt.audit.warnings > 0);
            let receipt_json = receipt_to_json(&rep.receipt);
            let mut body = render_gate_human(&rep.steps, &rep.receipt);
            body.push_str("\n---\n");
            body.push_str(&receipt_json);
            ToolCallResult {
                text: body,
                is_error: failed,
                structured: parse_json(&receipt_json).ok(),
            }
        }
        Err(err) => err_result(format!("Gate failed: {err}")),
    }
}

fn run_inspect_tool(root: &Path, args: Option<&BTreeMap<String, Value>>) -> ToolCallResult {
    let base = str_arg(args, "base");
    let head = str_arg(args, "head");
    match (base, head) {
        (Some(b), Some(h)) => {
            let base_raw = match fs::read_to_string(root.join(b)) {
                Ok(s) => s,
                Err(err) => {
                    return err_result(format!(
                        "Could not read base receipt '{b}': {err}. Generate a receipt first with `deslop_gate` (`receipt` parameter)."
                    ));
                }
            };
            let head_raw = match fs::read_to_string(root.join(h)) {
                Ok(s) => s,
                Err(err) => {
                    return err_result(format!(
                        "Could not read head receipt '{h}': {err}. Generate a receipt first with `deslop_gate` (`receipt` parameter)."
                    ));
                }
            };
            match (receipt_from_json(&base_raw), receipt_from_json(&head_raw)) {
                (Ok(br), Ok(hr)) => {
                    let d = diff_receipts(&br, &hr);
                    let dj = diff_to_json(&d);
                    let mut structured = BTreeMap::new();
                    structured.insert("mode".to_string(), Value::Str("diff".to_string()));
                    structured.insert("regressed".to_string(), Value::Bool(d.regressed));
                    if let Ok(parsed) = parse_json(&dj) {
                        structured.insert("diff".to_string(), parsed);
                    }
                    ToolCallResult {
                        text: format!("{}\n{dj}", render_diff_human(&d)),
                        is_error: d.regressed,
                        structured: Some(Value::Object(structured)),
                    }
                }
                (Err(e), _) | (_, Err(e)) => err_result(format!(
                    "Malformed receipt JSON: {e} Generate a valid receipt first with `deslop_gate` (`receipt` parameter)."
                )),
            }
        }
        (Some(_), None) | (None, Some(_)) => err_result(
            "Both `base` and `head` receipt paths are required to diff receipts; omit both to inspect a single `receipt`."
                .to_string(),
        ),
        (None, None) => {
            let rel = str_arg(args, "receipt").unwrap_or(".deslop/receipt.json");
            match fs::read_to_string(root.join(rel)).and_then(|s| {
                receipt_from_json(&s)
                    .map(|r| (r, s))
                    .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
            }) {
                Ok((rec, raw)) => {
                    let mut structured = BTreeMap::new();
                    structured.insert("mode".to_string(), Value::Str("single".to_string()));
                    if let Ok(parsed) = parse_json(&raw) {
                        structured.insert("receipt".to_string(), parsed);
                    }
                    ToolCallResult {
                        text: render_receipt_human(&rec),
                        is_error: false,
                        structured: Some(Value::Object(structured)),
                    }
                }
                Err(err) => err_result(format!(
                    "Could not inspect receipt '{rel}': {err}. Generate a receipt first with `deslop_gate` (`receipt` parameter)."
                )),
            }
        }
    }
}

fn run_deps_tool(root: &Path) -> ToolCallResult {
    match analyze_cargo_lock(root) {
        Ok(rep) => {
            let val = rep.into_json_value();
            ToolCallResult {
                text: to_json_string(&val, JsonStyle::Pretty),
                is_error: false,
                structured: Some(val),
            }
        }
        Err(err) => err_result(err),
    }
}

fn run_ai_sync_tool(root: &Path, args: Option<&BTreeMap<String, Value>>) -> ToolCallResult {
    let mode = if bool_arg(args, "check") {
        SyncMode::Check
    } else {
        SyncMode::Write
    };
    match sync_harnesses(root, mode) {
        Ok(rep) => {
            let drift_note = if rep.drifted.is_empty() {
                String::new()
            } else {
                format!(
                    "\nDrifted files: {}. Re-run `deslop_ai_sync` with `check: false` to regenerate them.",
                    rep.drifted.join(", ")
                )
            };
            let text = format!(
                "in_sync={}, total={}, written={}, drifted={}, unchanged={}{drift_note}",
                rep.in_sync,
                rep.total_files,
                rep.written.len(),
                rep.drifted.len(),
                rep.unchanged
            );
            ToolCallResult {
                text,
                is_error: !rep.in_sync,
                structured: Some(rep.to_json_value()),
            }
        }
        Err(err) => err_result(err),
    }
}

fn run_review_copy_tool(cli_helps: &[(&str, &str)]) -> ToolCallResult {
    let packet = build_copy_review_packet(
        cli_helps,
        &[
            core_scanner::rules::CORE_RULES,
            pack_rust::rules_catalog::RUST_RULES,
            pack_go::rules_catalog::GO_RULES,
            pack_ts::rules_catalog::TS_RULES,
            pack_wire::rules_catalog::WIRE_RULES,
        ],
    );
    let mut m = BTreeMap::new();
    m.insert("packet_markdown".to_string(), Value::Str(packet.clone()));
    ToolCallResult {
        text: packet,
        is_error: false,
        structured: Some(Value::Object(m)),
    }
}

fn run_selftest_tool(
    args: Option<&BTreeMap<String, Value>>,
    packs: &[&dyn LanguagePack],
) -> ToolCallResult {
    let keep = if bool_arg(args, "keep") {
        SelftestKeepMode::Keep
    } else {
        SelftestKeepMode::Cleanup
    };
    let rep = run_selftest(packs, keep);
    ToolCallResult {
        text: rep.render_human(),
        is_error: !rep.passed,
        structured: Some(rep.to_json_value()),
    }
}

fn run_crate_context_tool(root: &Path, args: Option<&BTreeMap<String, Value>>) -> ToolCallResult {
    if let Some(crate_name) = str_arg(args, "crate_name") {
        return match inspect_crate_surface(root, crate_name) {
            Ok(api) => ToolCallResult {
                text: api.render_markdown(),
                is_error: false,
                structured: Some(api.to_json_value()),
            },
            Err(err) => err_result(err),
        };
    }

    let res = if bool_arg(args, "write") {
        write_crate_context(root).map(|(rep, p)| (rep, Some(p)))
    } else {
        build_crate_context(root).map(|rep| (rep, None))
    };
    match res {
        Ok((rep, written_path)) => {
            let structured = rep.to_json_value(written_path.as_deref());
            ToolCallResult {
                text: rep.markdown,
                is_error: false,
                structured: Some(structured),
            }
        }
        Err(err) => err_result(err),
    }
}

fn bool_arg(args: Option<&BTreeMap<String, Value>>, key: &str) -> bool {
    args.and_then(|m| m.get(key))
        .is_some_and(|v| matches!(v, Value::Bool(true)))
}

fn str_arg<'a>(args: Option<&'a BTreeMap<String, Value>>, key: &str) -> Option<&'a str> {
    args.and_then(|m| m.get(key))
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
}

fn err_result(msg: String) -> ToolCallResult {
    ToolCallResult {
        text: msg,
        is_error: true,
        structured: None,
    }
}

fn parse_opt_lang(args: Option<&BTreeMap<String, Value>>) -> Result<Option<Lang>, String> {
    let Some(raw) = str_arg(args, "lang") else {
        return Ok(None);
    };
    Lang::parse(raw).map(Some).ok_or_else(|| {
        format!("Unknown language '{raw}' for `lang`. Supported: rust, go, typescript, ts, wire.")
    })
}
