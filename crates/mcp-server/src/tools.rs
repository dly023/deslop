//! MCP tool catalog (`tools/list`) and handlers (`tools/call`) delegating directly to core crates.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use ai_harness::review_packet::build_copy_review_packet;
use ai_harness::sync::{SyncMode, sync_harnesses};
use core_contract::json::{JsonStyle, Value, int_from_usize, to_json_string};
use core_contract::types::{Lang, OutputFormat, Phase, Status};
use core_ratchet::waiver::record_project_waiver;
use core_receipt::builder::{receipt_from_json, receipt_to_json};
use core_receipt::diff::{diff_receipts, diff_to_json};
use core_receipt::render::{
    render_check, render_diff_human, render_gate_human, render_receipt_human,
};
use core_runner::pack::{LanguagePack, ProbeLevel};
use core_runner::runner::{CheckOptions, GateOptions, ScanScope, run_check, run_doctor, run_gate};
use pack_go::GoPack;
use pack_rust::RustPack;
use pack_rust::deps::analyze_cargo_lock;
use pack_ts::TypeScriptPack;
use pack_wire::WirePack;

/// Normalized result returned to MCP clients.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolCallResult {
    /// Human or JSON payload delivered inside `content[0].text`.
    pub text: String,
    /// True when verification failed, arguments were invalid, or command execution failed.
    pub is_error: bool,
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
        "deslop_waive" => run_waive_tool(&root, args, &packs),
        "deslop_deps" => run_deps_tool(&root),
        "deslop_ai_sync" => run_ai_sync_tool(&root, args),
        "deslop_review_copy" => ToolCallResult {
            text: build_copy_review_packet(
                cli_helps,
                &[
                    core_scanner::rules::CORE_RULES,
                    pack_rust::rules_catalog::RUST_RULES,
                    pack_go::rules_catalog::GO_RULES,
                    pack_ts::rules_catalog::TS_RULES,
                    pack_wire::rules_catalog::WIRE_RULES,
                ],
            ),
            is_error: false,
        },
        other => ToolCallResult {
            text: format!("Unknown MCP tool '{other}'. Call `tools/list` to inspect valid tools."),
            is_error: true,
        },
    }
}

fn run_doctor_tool(root: &Path, packs: &[&dyn LanguagePack]) -> ToolCallResult {
    let checks = run_doctor(root, packs);
    let blocking = checks.iter().any(|c| c.level == ProbeLevel::Blocking);
    let mut text = String::from("=== Environment Doctor ===\n");
    for c in &checks {
        text.push_str(&format!("[{:?}] {}: {}\n", c.level, c.name, c.observation));
        if !c.action.is_empty() {
            text.push_str(&format!("  Action: {}\n", c.action));
        }
    }
    ToolCallResult {
        text,
        is_error: blocking,
    }
}

fn run_check_tool(
    root: &Path,
    args: Option<&BTreeMap<String, Value>>,
    packs: &[&dyn LanguagePack],
) -> ToolCallResult {
    let changed = args
        .and_then(|m| m.get("changed"))
        .is_some_and(|v| matches!(v, Value::Bool(true)));
    let strict = args
        .and_then(|m| m.get("strict"))
        .is_some_and(|v| matches!(v, Value::Bool(true)));
    let lang = args
        .and_then(|m| m.get("lang"))
        .and_then(Value::as_str)
        .and_then(Lang::parse);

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
            ToolCallResult {
                text: render_check(&rep.findings, &rep.summary, OutputFormat::Human),
                is_error: failed,
            }
        }
        Err(err) => ToolCallResult {
            text: format!("Check failed: {err}"),
            is_error: true,
        },
    }
}

fn run_gate_tool(
    root: &Path,
    args: Option<&BTreeMap<String, Value>>,
    packs: &[&dyn LanguagePack],
) -> ToolCallResult {
    let phase = args
        .and_then(|m| m.get("phase"))
        .and_then(Value::as_str)
        .and_then(Phase::parse)
        .unwrap_or(Phase::PostBuild);
    let strict = args
        .and_then(|m| m.get("strict"))
        .is_some_and(|v| matches!(v, Value::Bool(true)));
    let lang = args
        .and_then(|m| m.get("lang"))
        .and_then(Value::as_str)
        .and_then(Lang::parse);
    let receipt = args
        .and_then(|m| m.get("receipt"))
        .and_then(Value::as_str)
        .map(ToString::to_string);

    let mut opts = GateOptions::default_now(phase);
    opts.lang_filter = lang;
    opts.receipt_path = receipt;
    match run_gate(root, opts, packs) {
        Ok(rep) => {
            let failed = rep.receipt.status == Status::Fail
                || (strict && rep.receipt.status == Status::Degraded)
                || (strict && rep.receipt.audit.warnings > 0);
            let mut body = render_gate_human(&rep.steps, &rep.receipt);
            body.push_str("\n---\n");
            body.push_str(&receipt_to_json(&rep.receipt));
            ToolCallResult {
                text: body,
                is_error: failed,
            }
        }
        Err(err) => ToolCallResult {
            text: format!("Gate failed: {err}"),
            is_error: true,
        },
    }
}

fn run_inspect_tool(root: &Path, args: Option<&BTreeMap<String, Value>>) -> ToolCallResult {
    let base = args.and_then(|m| m.get("base")).and_then(Value::as_str);
    let head = args.and_then(|m| m.get("head")).and_then(Value::as_str);
    if let (Some(b), Some(h)) = (base, head) {
        let Ok(base_raw) = fs::read_to_string(root.join(b)) else {
            return ToolCallResult {
                text: format!("Could not read base receipt '{b}'."),
                is_error: true,
            };
        };
        let Ok(head_raw) = fs::read_to_string(root.join(h)) else {
            return ToolCallResult {
                text: format!("Could not read head receipt '{h}'."),
                is_error: true,
            };
        };
        match (receipt_from_json(&base_raw), receipt_from_json(&head_raw)) {
            (Ok(br), Ok(hr)) => {
                let d = diff_receipts(&br, &hr);
                ToolCallResult {
                    text: format!("{}\n{}", render_diff_human(&d), diff_to_json(&d)),
                    is_error: d.regressed,
                }
            }
            (Err(e), _) | (_, Err(e)) => ToolCallResult {
                text: format!("Malformed receipt JSON: {e}"),
                is_error: true,
            },
        }
    } else {
        let rel = args
            .and_then(|m| m.get("receipt"))
            .and_then(Value::as_str)
            .unwrap_or(".deslop/receipt.json");
        match fs::read_to_string(root.join(rel)).and_then(|s| {
            receipt_from_json(&s)
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
        }) {
            Ok(rec) => ToolCallResult {
                text: render_receipt_human(&rec),
                is_error: false,
            },
            Err(err) => ToolCallResult {
                text: format!("Could not inspect receipt '{rel}': {err}"),
                is_error: true,
            },
        }
    }
}

fn run_waive_tool(
    root: &Path,
    args: Option<&BTreeMap<String, Value>>,
    packs: &[&dyn LanguagePack],
) -> ToolCallResult {
    let rule = args
        .and_then(|m| m.get("rule"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let reason = args
        .and_then(|m| m.get("reason"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let file = args.and_then(|m| m.get("file")).and_then(Value::as_str);
    let expires_on = args
        .and_then(|m| m.get("expires_on"))
        .and_then(Value::as_str);

    let known = core_scanner::rules::CORE_RULES.iter().any(|r| r.id == rule)
        || packs.iter().any(|p| p.rules().iter().any(|r| r.id == rule));
    if !known {
        return ToolCallResult {
            text: format!("Unknown rule '{rule}'. Run `deslop_check` to see valid rule IDs."),
            is_error: true,
        };
    }
    match record_project_waiver(root, rule, reason, file, expires_on) {
        Ok(entry) => ToolCallResult {
            text: format!(
                "Recorded waiver for '{}' at .deslop/waivers.json.",
                entry.rule
            ),
            is_error: false,
        },
        Err(err) => ToolCallResult {
            text: format!("Waive rejected: {err}"),
            is_error: true,
        },
    }
}

fn run_deps_tool(root: &Path) -> ToolCallResult {
    match analyze_cargo_lock(root) {
        Ok(rep) => {
            let mut dups = BTreeMap::new();
            for (k, v) in rep.duplicate_crates {
                dups.insert(k, Value::Array(v.into_iter().map(Value::Str).collect()));
            }
            let mut m = BTreeMap::new();
            m.insert(
                "total_packages".to_string(),
                int_from_usize(rep.total_packages),
            );
            m.insert("duplicate_crates".to_string(), Value::Object(dups));
            ToolCallResult {
                text: to_json_string(&Value::Object(m), JsonStyle::Pretty),
                is_error: false,
            }
        }
        Err(err) => ToolCallResult {
            text: err,
            is_error: true,
        },
    }
}

fn run_ai_sync_tool(root: &Path, args: Option<&BTreeMap<String, Value>>) -> ToolCallResult {
    let check_only = args
        .and_then(|m| m.get("check"))
        .is_some_and(|v| matches!(v, Value::Bool(true)));
    let mode = if check_only {
        SyncMode::Check
    } else {
        SyncMode::Write
    };
    match sync_harnesses(root, mode) {
        Ok(rep) => ToolCallResult {
            text: format!(
                "in_sync={}, total={}, written={}, drifted={}, unchanged={}",
                rep.in_sync,
                rep.total_files,
                rep.written.len(),
                rep.drifted.len(),
                rep.unchanged
            ),
            is_error: !rep.in_sync,
        },
        Err(err) => ToolCallResult {
            text: err,
            is_error: true,
        },
    }
}
