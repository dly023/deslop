//! CLI handler for workspace Dependency Structure Matrix (`deslop dsm`).

use std::path::Path;

use core_contract::config::load_repo_config;
use core_contract::json::{JsonStyle, to_json_string};
use core_scanner::dsm::{build_dsm, load_workspace_graph};

use crate::args::CliOutput;
use crate::io_out::{write_err, write_out};

pub(crate) fn handle_dsm(root: &Path, output: CliOutput) -> i32 {
    let cfg = match load_repo_config(root) {
        Ok(c) => c,
        Err(err) => {
            write_err(&format!("DSM check failed: {err}\n"));
            return 1;
        }
    };
    let graph = load_workspace_graph(root);
    let rep = build_dsm(&graph, &cfg.crate_order, &cfg.layer_order);
    let clean = rep.upper_violations.is_empty();
    if output == CliOutput::Json {
        write_out(&to_json_string(&rep.to_json_value(), JsonStyle::Pretty));
    } else {
        write_out(&rep.render_human());
    }
    if clean { 0 } else { 2 }
}
