//! CLI handlers for `deslop ai` and `deslop mcp`.

use std::collections::BTreeMap;
use std::path::Path;

use ai_harness::review_packet::build_copy_review_packet;
use ai_harness::sync::{SyncMode, sync_harnesses};
use core_contract::json::{JsonStyle, Value, int_from_usize, to_json_string};

use crate::args::CliOutput;
use crate::help::all_help_pages;
use crate::io_out::{write_err, write_out};

pub(crate) fn handle_ai_sync(out_dir: &Path, mode: SyncMode, output: CliOutput) -> i32 {
    match sync_harnesses(out_dir, mode) {
        Ok(rep) => {
            if output == CliOutput::Json {
                let mut m = BTreeMap::new();
                m.insert("in_sync".to_string(), Value::Bool(rep.in_sync));
                m.insert("total_files".to_string(), int_from_usize(rep.total_files));
                m.insert("unchanged".to_string(), int_from_usize(rep.unchanged));
                m.insert(
                    "written".to_string(),
                    Value::Array(rep.written.into_iter().map(Value::Str).collect()),
                );
                m.insert(
                    "drifted".to_string(),
                    Value::Array(rep.drifted.into_iter().map(Value::Str).collect()),
                );
                write_out(&to_json_string(&Value::Object(m), JsonStyle::Pretty));
            } else if mode == SyncMode::Check {
                if rep.in_sync {
                    write_out(&format!(
                        "OK: All {} generated plugin/skill/agent files match canonical `ai/` sources.\n",
                        rep.total_files
                    ));
                } else {
                    write_out("DRIFT DETECTED: Generated harness files are out of sync:\n");
                    for d in &rep.drifted {
                        write_out(&format!("  - {d}\n"));
                    }
                    write_out("Run `deslop ai sync` to regenerate them cleanly.\n");
                }
            } else {
                write_out(&format!(
                    "Synced {} harness files ({} updated, {} unchanged).\n",
                    rep.total_files,
                    rep.written.len(),
                    rep.unchanged
                ));
            }
            if rep.in_sync { 0 } else { 2 }
        }
        Err(err) => {
            write_err(&format!("AI sync failed: {err}\n"));
            1
        }
    }
}

pub(crate) fn handle_ai_review_copy(output: CliOutput) -> i32 {
    let packet = build_copy_review_packet(
        all_help_pages(),
        &[
            core_scanner::rules::CORE_RULES,
            pack_rust::rules_catalog::RUST_RULES,
            pack_go::rules_catalog::GO_RULES,
            pack_ts::rules_catalog::TS_RULES,
            pack_wire::rules_catalog::WIRE_RULES,
        ],
    );
    if output == CliOutput::Json {
        let mut m = BTreeMap::new();
        m.insert("packet_markdown".to_string(), Value::Str(packet));
        write_out(&to_json_string(&Value::Object(m), JsonStyle::Pretty));
    } else {
        write_out(&packet);
    }
    0
}

pub(crate) fn handle_mcp() -> i32 {
    match mcp_server::run_stdio_server(all_help_pages()) {
        Ok(()) => 0,
        Err(err) => {
            write_err(&format!("MCP server error: {err}\n"));
            1
        }
    }
}
