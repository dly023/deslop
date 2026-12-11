//! Strict CLI argument parser that rejects unknown flags on every subcommand.

use std::path::PathBuf;

pub(crate) use crate::args_mcp::{CliOutput, TaintPolicy};
use crate::args_mcp::{McpAction, parse_mcp_args, req_val, unknown_flag};
use ai_harness::sync::SyncMode;
use core_contract::types::{Lang, OutputFormat, Phase, StrictMode};
use core_runner::pack::FailFastMode;
use core_runner::runner::{ApplyMode, ScanScope};
use core_runner::selftest::SelftestKeepMode;

/// Whether `deslop ai crate-context` prints only or writes `.deslop/crate-context.md`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CrateContextMode {
    PrintOnly,
    WriteFile,
}

/// Parsed command ready for execution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Command {
    /// Print top-level or subcommand help.
    Help(Option<String>),
    /// Check local tools and configuration conflicts (`deslop doctor`).
    Doctor { root: PathBuf, output: CliOutput },
    /// Preview or create starter guardrails (`deslop init`).
    Init {
        root: PathBuf,
        apply: ApplyMode,
        output: CliOutput,
    },
    /// Run sub-second static D0 checks (`deslop check`).
    Check {
        root: PathBuf,
        scope: ScanScope,
        strict: StrictMode,
        lang: Option<Lang>,
        format: OutputFormat,
    },
    /// Run staged verification (`D0` + `D1`) and emit a receipt (`deslop gate`).
    Gate {
        root: PathBuf,
        phase: Phase,
        strict: StrictMode,
        taint: TaintPolicy,
        fail_fast: FailFastMode,
        lang: Option<Lang>,
        skip: Vec<String>,
        receipt: Option<String>,
        output: CliOutput,
    },
    /// Read a receipt or diff base vs. head receipts for regressions (`deslop inspect`).
    Inspect {
        root: PathBuf,
        receipt: PathBuf,
        diff: Option<(PathBuf, PathBuf)>,
        output: CliOutput,
    },
    /// Record an explicit, justified rule waiver (`deslop waive`).
    Waive {
        root: PathBuf,
        rule: String,
        reason: String,
        file: Option<String>,
        expires_on: Option<String>,
        output: CliOutput,
    },
    /// Inspect `Cargo.lock` duplicate crate versions and native TLS crates (`deslop deps`).
    Deps { root: PathBuf, output: CliOutput },
    /// Print workspace Dependency Structure Matrix and coupling metrics (`deslop dsm`).
    Dsm { root: PathBuf, output: CliOutput },
    /// Parse `cargo build --timings` HTML and highlight slow duplicate crates (`deslop timings`).
    Timings {
        root: PathBuf,
        file: Option<PathBuf>,
        output: CliOutput,
    },
    /// Generate or drift-check Antigravity/Claude/Codex/Cursor plugin files (`deslop ai sync`).
    AiSync {
        out: PathBuf,
        mode: SyncMode,
        output: CliOutput,
    },
    /// Build a blinded copy-clarity review packet across help, rules, and skills (`deslop ai review-copy`).
    AiReviewCopy { output: CliOutput },
    /// Generate offline crate-context guidance from Cargo.toml and Cargo.lock (`deslop ai crate-context`).
    AiCrateContext {
        root: PathBuf,
        crate_name: Option<String>,
        mode: CrateContextMode,
        output: CliOutput,
    },
    /// Run live planted-defect verification across static rules and receipt diffs (`deslop selftest`).
    Selftest {
        keep: SelftestKeepMode,
        output: CliOutput,
    },
    /// Run or configure the stdio JSON-RPC 2.0 MCP server (`deslop mcp`).
    Mcp(McpAction),
}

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
        other => Err(format!(
            "Unknown command '{other}'. Valid commands: doctor, init, check, gate, inspect, waive, deps, dsm, timings, selftest, ai, mcp. Run `deslop --help` to see usage."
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
    let mut strict = StrictMode::Standard;
    let mut lang = None;
    let mut format = OutputFormat::Human;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--cwd" => root = PathBuf::from(req_val(args, &mut i, "--cwd", "check")?),
            "--changed" => scope = ScanScope::ChangedOnly,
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

fn parse_inspect(args: &[String]) -> Result<Command, String> {
    let mut root = PathBuf::from(".");
    let mut receipt = PathBuf::from(".deslop/receipt.json");
    let mut receipt_set = false;
    let mut diff: Option<(PathBuf, PathBuf)> = None;
    let mut output = CliOutput::Human;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--cwd" => root = PathBuf::from(req_val(args, &mut i, "--cwd", "inspect")?),
            "--json" => output = CliOutput::Json,
            "--diff" => {
                let Some(base_str) = args.get(i + 1).filter(|s| !s.starts_with('-')) else {
                    return Err("Option `--diff` requires two receipt paths: `--diff <base-receipt.json> <head-receipt.json>`. Run `deslop inspect --help` for examples.".to_string());
                };
                let Some(head_str) = args.get(i + 2).filter(|s| !s.starts_with('-')) else {
                    return Err("Option `--diff` requires two receipt paths: `--diff <base-receipt.json> <head-receipt.json>`. Run `deslop inspect --help` for examples.".to_string());
                };
                i += 2;
                diff = Some((PathBuf::from(base_str), PathBuf::from(head_str)));
            }
            arg if !arg.starts_with('-') && !receipt_set => {
                receipt = PathBuf::from(arg);
                receipt_set = true;
            }
            arg if !arg.starts_with('-') => {
                return Err(format!(
                    "Unexpected positional argument '{arg}'. To compare two receipts, pass `--diff <base-receipt.json> <head-receipt.json>`. Run `deslop inspect --help`."
                ));
            }
            bad => return Err(unknown_flag("inspect", bad)),
        }
        i += 1;
    }
    Ok(Command::Inspect {
        root,
        receipt,
        diff,
        output,
    })
}

fn parse_waive(args: &[String]) -> Result<Command, String> {
    let mut root = PathBuf::from(".");
    let mut rule: Option<String> = None;
    let mut reason: Option<String> = None;
    let mut file: Option<String> = None;
    let mut expires_on: Option<String> = None;
    let mut output = CliOutput::Human;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--cwd" => root = PathBuf::from(req_val(args, &mut i, "--cwd", "waive")?),
            "--reason" => reason = Some(req_val(args, &mut i, "--reason", "waive")?.to_string()),
            "--file" => file = Some(req_val(args, &mut i, "--file", "waive")?.to_string()),
            "--expires" => {
                expires_on = Some(req_val(args, &mut i, "--expires", "waive")?.to_string());
            }
            "--json" => output = CliOutput::Json,
            arg if !arg.starts_with('-') && rule.is_none() => rule = Some(arg.to_string()),
            arg if !arg.starts_with('-') => {
                return Err(format!(
                    "Unexpected positional argument '{arg}' (rule ID was already set). Run `deslop waive --help` to see usage."
                ));
            }
            bad => return Err(unknown_flag("waive", bad)),
        }
        i += 1;
    }
    let rule_id = rule.ok_or_else(|| {
        "Missing <RULE_ID>. Usage: `deslop waive <RULE_ID> --reason \"<explanation >= 12 chars>\"`. Run `deslop waive --help` for examples."
            .to_string()
    })?;
    let reason_text = reason.ok_or_else(|| {
        "Missing `--reason`. You must explain the invariant or constraint justifying this waiver (for example: `--reason \"Verified non-empty by parser invariant above\"`)."
            .to_string()
    })?;
    Ok(Command::Waive {
        root,
        rule: rule_id,
        reason: reason_text,
        file,
        expires_on,
        output,
    })
}

fn parse_root_and_output(args: &[String], cmd: &str) -> Result<(PathBuf, CliOutput), String> {
    let mut root = PathBuf::from(".");
    let mut output = CliOutput::Human;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--cwd" => root = PathBuf::from(req_val(args, &mut i, "--cwd", cmd)?),
            "--json" => output = CliOutput::Json,
            bad => return Err(unknown_flag(cmd, bad)),
        }
        i += 1;
    }
    Ok((root, output))
}

fn parse_timings(args: &[String]) -> Result<Command, String> {
    let mut root = PathBuf::from(".");
    let mut file: Option<PathBuf> = None;
    let mut output = CliOutput::Human;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--cwd" => root = PathBuf::from(req_val(args, &mut i, "--cwd", "timings")?),
            "--file" => file = Some(PathBuf::from(req_val(args, &mut i, "--file", "timings")?)),
            "--json" => output = CliOutput::Json,
            bad => return Err(unknown_flag("timings", bad)),
        }
        i += 1;
    }
    Ok(Command::Timings { root, file, output })
}

fn parse_ai(args: &[String]) -> Result<Command, String> {
    let Some(sub) = args.first().map(String::as_str) else {
        return Err(
            "Missing `ai` subcommand. Expected `deslop ai sync`, `deslop ai review-copy`, or `deslop ai crate-context`. Run `deslop ai --help` for usage."
                .to_string(),
        );
    };
    let rest = &args[1..];
    match sub {
        "sync" => {
            let mut out = PathBuf::from(".");
            let mut mode = SyncMode::Write;
            let mut output = CliOutput::Human;
            let mut i = 0;
            while i < rest.len() {
                match rest[i].as_str() {
                    "--out" | "--cwd" => {
                        let flag = rest[i].as_str();
                        out = PathBuf::from(req_val(rest, &mut i, flag, "ai")?);
                    }
                    "--check" => mode = SyncMode::Check,
                    "--json" => output = CliOutput::Json,
                    bad => return Err(unknown_flag("ai", bad)),
                }
                i += 1;
            }
            Ok(Command::AiSync { out, mode, output })
        }
        "review-copy" => {
            let mut output = CliOutput::Human;
            for arg in rest {
                match arg.as_str() {
                    "--json" => output = CliOutput::Json,
                    bad => return Err(unknown_flag("ai", bad)),
                }
            }
            Ok(Command::AiReviewCopy { output })
        }
        "crate-context" => parse_ai_crate_context(rest),
        other => Err(format!(
            "Unknown `ai` subcommand '{other}'. Expected `sync`, `review-copy`, or `crate-context`. Run `deslop ai --help`."
        )),
    }
}

fn parse_selftest(args: &[String]) -> Result<Command, String> {
    let mut keep = SelftestKeepMode::Cleanup;
    let mut output = CliOutput::Human;
    for arg in args {
        match arg.as_str() {
            "--keep" => keep = SelftestKeepMode::Keep,
            "--json" => output = CliOutput::Json,
            bad => return Err(unknown_flag("selftest", bad)),
        }
    }
    Ok(Command::Selftest { keep, output })
}

fn parse_ai_crate_context(rest: &[String]) -> Result<Command, String> {
    let mut root = PathBuf::from(".");
    let mut crate_name: Option<String> = None;
    let mut mode = CrateContextMode::PrintOnly;
    let mut output = CliOutput::Human;
    let mut i = 0;
    while i < rest.len() {
        match rest[i].as_str() {
            "--cwd" => root = PathBuf::from(req_val(rest, &mut i, "--cwd", "ai")?),
            "--crate" => crate_name = Some(req_val(rest, &mut i, "--crate", "ai")?.to_string()),
            "--write" => mode = CrateContextMode::WriteFile,
            "--json" => output = CliOutput::Json,
            bad => return Err(unknown_flag("ai", bad)),
        }
        i += 1;
    }
    Ok(Command::AiCrateContext {
        root,
        crate_name,
        mode,
        output,
    })
}
