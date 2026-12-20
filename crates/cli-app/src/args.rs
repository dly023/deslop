//! Strict CLI argument parser that rejects unknown flags on every subcommand.

use std::path::PathBuf;

pub(crate) use crate::args_mcp::{CliOutput, TaintPolicy};
use crate::args_mcp::{parse_mcp_args, req_val, unknown_flag};
use crate::args_sub::{
    parse_ai, parse_inspect, parse_root_and_output, parse_selftest, parse_timings, parse_waive,
};
pub(crate) use crate::args_types::{Command, CrateContextMode};
use crate::cmd_hook::parse_hook_args;
use core_contract::types::{Lang, OutputFormat, Phase, StrictMode};
use core_runner::pack::FailFastMode;
use core_runner::runner::{ApplyMode, ScanScope};
use core_scanner::git_diff::validate_git_rev;

/// Parses raw CLI arguments (excluding `argv[0]`) into `Command`.
///
/// # Errors
/// Rejects missing arguments or unknown flags with clear instructions pointing to `--help`.
pub(crate) fn parse_args(args: &[String]) -> Result<Command, String> {
    let Some(first) = args.first().map(String::as_str) else {
        return Ok(Command::Help(None));
    };
    if matches!(first, "-h" | "--help" | "help") {
        let topic = args.get(1).cloned();
        return Ok(Command::Help(topic));
    }
    let rest = &args[1..];
    if rest.iter().any(|a| matches!(a.as_str(), "-h" | "--help")) {
        return Ok(Command::Help(Some(first.to_string())));
    }

    match first {
        "doctor" => parse_doctor(rest),
        "init" => parse_init(rest),
        "check" => parse_check(rest),
        "gate" => parse_gate(rest),
        "inspect" => parse_inspect(rest),
        "waive" => parse_waive(rest),
        "deps" => {
            parse_root_and_output(rest, "deps").map(|(root, output)| Command::Deps { root, output })
        }
        "dsm" => {
            parse_root_and_output(rest, "dsm").map(|(root, output)| Command::Dsm { root, output })
        }
        "timings" => parse_timings(rest),
        "ai" => parse_ai(rest),
        "selftest" => parse_selftest(rest),
        "mcp" => parse_mcp_args(rest).map(Command::Mcp),
        "hook" => parse_hook_args(rest).map(Command::Hook),
        other => Err(format!(
            "Unknown command '{other}'. Valid commands: doctor, init, check, gate, inspect, waive, deps, dsm, timings, selftest, ai, mcp, hook. Run `deslop --help` to see usage."
        )),
    }
}

fn parse_doctor(args: &[String]) -> Result<Command, String> {
    let mut root = PathBuf::from(".");
    let mut output = CliOutput::Human;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--cwd" => root = PathBuf::from(req_val(args, &mut i, "--cwd", "doctor")?),
            "--json" => output = CliOutput::Json,
            bad => return Err(unknown_flag("doctor", bad)),
        }
        i += 1;
    }
    Ok(Command::Doctor { root, output })
}

fn parse_init(args: &[String]) -> Result<Command, String> {
    let mut root = PathBuf::from(".");
    let mut apply = ApplyMode::DryRun;
    let mut output = CliOutput::Human;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--cwd" => root = PathBuf::from(req_val(args, &mut i, "--cwd", "init")?),
            "--apply" => apply = ApplyMode::Apply,
            "--dry-run" => apply = ApplyMode::DryRun,
            "--json" => output = CliOutput::Json,
            bad => return Err(unknown_flag("init", bad)),
        }
        i += 1;
    }
    Ok(Command::Init {
        root,
        apply,
        output,
    })
}

fn parse_check(args: &[String]) -> Result<Command, String> {
    let mut root = PathBuf::from(".");
    let mut scope = ScanScope::FullRepo;
    let mut base_rev = None;
    let mut strict = StrictMode::Standard;
    let mut lang = None;
    let mut format = OutputFormat::Human;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--cwd" => root = PathBuf::from(req_val(args, &mut i, "--cwd", "check")?),
            "--changed" => scope = ScanScope::ChangedOnly,
            "--changed-lines" => scope = ScanScope::ChangedLines,
            "--base" => {
                let raw = req_val(args, &mut i, "--base", "check")?;
                base_rev = Some(validate_git_rev(raw)?.to_string());
                if scope == ScanScope::FullRepo {
                    scope = ScanScope::ChangedLines;
                }
            }
            "--strict" => strict = StrictMode::Strict,
            "--json" => format = OutputFormat::Json,
            "--sarif" => format = OutputFormat::Sarif,
            "--github" => format = OutputFormat::Github,
            "--lang" => {
                let raw = req_val(args, &mut i, "--lang", "check")?;
                lang = Some(Lang::parse(raw).ok_or_else(|| {
                    format!("Unknown language '{raw}' for `--lang`. Supported: rust, go, typescript, ts, wire.")
                })?);
            }
            "--format" => {
                let raw = req_val(args, &mut i, "--format", "check")?;
                format = match raw.to_ascii_lowercase().as_str() {
                    "human" => OutputFormat::Human,
                    "json" => OutputFormat::Json,
                    "sarif" => OutputFormat::Sarif,
                    "github" => OutputFormat::Github,
                    other => {
                        return Err(format!(
                            "Unknown output format '{other}' for `--format`. Expected one of: human, json, sarif, github."
                        ));
                    }
                };
            }
            bad => return Err(unknown_flag("check", bad)),
        }
        i += 1;
    }
    Ok(Command::Check {
        root,
        scope,
        base_rev,
        strict,
        lang,
        format,
    })
}

fn parse_gate(args: &[String]) -> Result<Command, String> {
    let mut root = PathBuf::from(".");
    let mut phase = Phase::PostBuild;
    let mut strict = StrictMode::Standard;
    let mut taint = TaintPolicy::Allow;
    let mut fail_fast = FailFastMode::RunAll;
    let mut lang = None;
    let mut skip = Vec::new();
    let mut receipt = None;
    let mut output = CliOutput::Human;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--cwd" => root = PathBuf::from(req_val(args, &mut i, "--cwd", "gate")?),
            "--phase" => {
                let raw = req_val(args, &mut i, "--phase", "gate")?;
                phase = match Phase::parse(raw) {
                    Some(Phase::Init) | None => {
                        return Err(format!(
                            "Unknown or unsupported phase '{raw}' for `deslop gate --phase`. Expected: pre-commit, post-build, or pre-pr. (Use `deslop doctor` or `deslop init` for init-phase checks.)"
                        ));
                    }
                    Some(p) => p,
                };
            }
            "--strict" => strict = StrictMode::Strict,
            "--require-untainted" => taint = TaintPolicy::Reject,
            "--fail-fast" => fail_fast = FailFastMode::StopOnFailure,
            "--json" => output = CliOutput::Json,
            "--lang" => {
                let raw = req_val(args, &mut i, "--lang", "gate")?;
                lang = Some(Lang::parse(raw).ok_or_else(|| {
                    format!("Unknown language '{raw}' for `--lang`. Supported: rust, go, typescript, ts, wire.")
                })?);
            }
            "--skip" => {
                let csv = req_val(args, &mut i, "--skip", "gate")?;
                for item in csv.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                    skip.push(item.to_string());
                }
            }
            "--receipt" => {
                if let Some(next) = args.get(i + 1)
                    && !next.starts_with('-')
                {
                    i += 1;
                    receipt = Some(next.clone());
                } else {
                    receipt = Some(".deslop/receipt.json".to_string());
                }
            }
            bad => return Err(unknown_flag("gate", bad)),
        }
        i += 1;
    }
    Ok(Command::Gate {
        root,
        phase,
        strict,
        taint,
        fail_fast,
        lang,
        skip,
        receipt,
        output,
    })
}
