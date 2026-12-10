//! CLI handlers for Rust lockfile audit (`deslop deps`) and build timing analysis (`deslop timings`).

use std::path::Path;

use core_contract::json::{JsonStyle, to_json_string};
use pack_rust::deps::analyze_cargo_lock;
use pack_rust::timings::analyze_build_timings;

use crate::args::CliOutput;
use crate::io_out::{write_err, write_out};

pub(crate) fn handle_deps(root: &Path, output: CliOutput) -> i32 {
    match analyze_cargo_lock(root) {
        Ok(rep) => {
            if output == CliOutput::Json {
                write_out(&to_json_string(&rep.into_json_value(), JsonStyle::Pretty));
            } else {
                write_out(&rep.render_human());
            }
            0
        }
        Err(err) => {
            write_err(&format!("Deps check failed: {err}\n"));
            1
        }
    }
}

pub(crate) fn handle_timings(root: &Path, file: Option<&Path>, output: CliOutput) -> i32 {
    match analyze_build_timings(root, file) {
        Ok(rep) => {
            if output == CliOutput::Json {
                write_out(&to_json_string(&rep.into_json_value(), JsonStyle::Pretty));
            } else {
                write_out(&rep.render_human());
            }
            0
        }
        Err(err) => {
            write_err(&format!("Timings failed: {err}\n"));
            1
        }
    }
}
