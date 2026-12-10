//! CLI handlers for `deslop ai` (`sync`, `review-copy`, `crate-context`).

use std::collections::BTreeMap;
use std::path::Path;

use ai_harness::review_packet::build_copy_review_packet;
use ai_harness::sync::{SyncMode, sync_harnesses};
use core_contract::json::{JsonStyle, Value, to_json_string};
use pack_rust::crate_context::{build_crate_context, inspect_crate_surface, write_crate_context};

use crate::args::{CliOutput, CrateContextMode};
use crate::help::all_help_pages;
use crate::io_out::{write_err, write_out};

pub(crate) fn handle_ai_sync(out_dir: &Path, mode: SyncMode, output: CliOutput) -> i32 {
    match sync_harnesses(out_dir, mode) {
        Ok(rep) => {
            if output == CliOutput::Json {
                write_out(&to_json_string(&rep.to_json_value(), JsonStyle::Pretty));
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

pub(crate) fn handle_ai_crate_context(
    root: &Path,
    crate_name: Option<&str>,
    mode: CrateContextMode,
    output: CliOutput,
) -> i32 {
    if let Some(name) = crate_name {
        return match inspect_crate_surface(root, name) {
            Ok(api) => {
                if output == CliOutput::Json {
                    write_out(&to_json_string(&api.to_json_value(), JsonStyle::Pretty));
                } else {
                    write_out(&api.render_markdown());
                }
                0
            }
            Err(err) => {
                write_err(&format!("Crate API inspection failed: {err}\n"));
                1
            }
        };
    }

    let res = match mode {
        CrateContextMode::WriteFile => write_crate_context(root).map(|(rep, p)| (rep, Some(p))),
        CrateContextMode::PrintOnly => build_crate_context(root).map(|rep| (rep, None)),
    };
    match res {
        Ok((rep, written_path)) => {
            if output == CliOutput::Json {
                write_out(&to_json_string(
                    &rep.to_json_value(written_path.as_deref()),
                    JsonStyle::Pretty,
                ));
            } else {
                write_out(&rep.markdown);
                if let Some(p) = written_path {
                    write_out(&format!("\nWrote crate context to {}\n", p.display()));
                }
            }
            0
        }
        Err(err) => {
            write_err(&format!("Crate context failed: {err}\n"));
            1
        }
    }
}
