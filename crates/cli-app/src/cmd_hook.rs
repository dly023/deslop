//! CLI handlers for `deslop hook` (`stop-gate` and `print`).

use std::io::{IsTerminal, Read};
use std::path::PathBuf;

use core_contract::types::StrictMode;
use core_runner::pack::LanguagePack;
use core_runner::runner::ScanScope;
use core_runner::stop_gate::{
    StopGateActivation, StopGateOptions, default_stop_gate_state_dir, run_stop_gate,
};

use crate::args_mcp::{req_val, unknown_flag};
use crate::io_out::write_out;

const MAX_HOOK_STDIN_BYTES: u64 = 256 * 1024;

/// Target agent harness snippet for `deslop hook print`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HookClientFilter {
    Claude,
    Codex,
    All,
}

/// Parsed `deslop hook` subcommand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum HookAction {
    StopGate {
        cwd: Option<PathBuf>,
        session_id: Option<String>,
        scope: ScanScope,
        strict: StrictMode,
        activation: StopGateActivation,
        max_rounds: Option<u32>,
        state_dir: Option<PathBuf>,
    },
    Print {
        client: HookClientFilter,
    },
}

/// Parses arguments following `deslop hook`.
///
/// # Errors
/// Rejects unknown subcommands, invalid scope/round values, or missing option values.
pub(crate) fn parse_hook_args(args: &[String]) -> Result<HookAction, String> {
    let Some(sub) = args.first().map(String::as_str) else {
        return Err(
            "Missing `hook` subcommand. Expected `deslop hook stop-gate` or `deslop hook print`. Run `deslop hook --help`."
                .to_string(),
        );
    };
    let rest = &args[1..];
    match sub {
        "stop-gate" => parse_stop_gate_args(rest),
        "print" => parse_hook_print_args(rest),
        other => Err(format!(
            "Unknown `hook` subcommand '{other}'. Expected `stop-gate` or `print`. Run `deslop hook --help`."
        )),
    }
}

fn parse_stop_gate_args(args: &[String]) -> Result<HookAction, String> {
    let mut cwd = None;
    let mut session_id = None;
    let mut scope = ScanScope::ChangedLines;
    let mut strict = StrictMode::Standard;
    let mut activation = StopGateActivation::RespectConfig;
    let mut max_rounds = None;
    let mut state_dir = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--cwd" => cwd = Some(PathBuf::from(req_val(args, &mut i, "--cwd", "hook")?)),
            "--session-id" => {
                session_id = Some(req_val(args, &mut i, "--session-id", "hook")?.to_string());
            }
            "--scope" => {
                let raw = req_val(args, &mut i, "--scope", "hook")?;
                scope = match raw.to_ascii_lowercase().as_str() {
                    "changed-lines" | "lines" => ScanScope::ChangedLines,
                    "changed" | "dirty-files" => ScanScope::ChangedOnly,
                    "full" | "all" => ScanScope::FullRepo,
                    other => {
                        return Err(format!(
                            "Unknown scope '{other}' for `--scope`. Expected: changed-lines, changed, or full."
                        ));
                    }
                };
            }
            "--strict" => strict = StrictMode::Strict,
            "--force" => activation = StopGateActivation::ForceEnable,
            "--max-rounds" => {
                let raw = req_val(args, &mut i, "--max-rounds", "hook")?;
                let parsed = raw.parse::<u32>().map_err(|_| {
                    format!("Invalid `--max-rounds` value '{raw}': expected an integer in 1..=32.")
                })?;
                if !(1..=32).contains(&parsed) {
                    return Err(
                        "Invalid `--max-rounds`: value must be between 1 and 32.".to_string()
                    );
                }
                max_rounds = Some(parsed);
            }
            "--state-dir" => {
                state_dir = Some(PathBuf::from(req_val(args, &mut i, "--state-dir", "hook")?));
            }
            bad => return Err(unknown_flag("hook", bad)),
        }
        i += 1;
    }

    Ok(HookAction::StopGate {
        cwd,
        session_id,
        scope,
        strict,
        activation,
        max_rounds,
        state_dir,
    })
}

fn parse_hook_print_args(args: &[String]) -> Result<HookAction, String> {
    let mut client = HookClientFilter::All;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--client" => {
                let raw = req_val(args, &mut i, "--client", "hook")?;
                client = match raw.to_ascii_lowercase().as_str() {
                    "claude" | "claude-code" => HookClientFilter::Claude,
                    "codex" => HookClientFilter::Codex,
                    "all" | "both" => HookClientFilter::All,
                    other => {
                        return Err(format!(
                            "Unknown client '{other}' for `--client`. Expected: claude, codex, or all."
                        ));
                    }
                };
            }
            bad => return Err(unknown_flag("hook", bad)),
        }
        i += 1;
    }
    Ok(HookAction::Print { client })
}

pub(crate) fn handle_hook_action(action: HookAction, packs: &[&dyn LanguagePack]) -> i32 {
    match action {
        HookAction::StopGate {
            cwd,
            session_id,
            scope,
            strict,
            activation,
            max_rounds,
            state_dir,
        } => {
            let stdin_json = read_piped_stdin_bounded();
            let opts = StopGateOptions {
                cwd_override: cwd,
                session_id_override: session_id,
                scope,
                strict,
                activation,
                max_rounds_override: max_rounds,
                state_dir: state_dir.unwrap_or_else(default_stop_gate_state_dir),
            };
            let decision = run_stop_gate(&opts, stdin_json.as_deref(), packs);
            let val = decision.to_json_value();
            write_out(&format!("{val}\n"));
            0
        }
        HookAction::Print { client } => {
            let claude_snippet = r#"# Claude Code (.claude/settings.json)
{
  "hooks": {
    "Stop": [
      {
        "hooks": [
          {
            "type": "command",
            "command": "deslop hook stop-gate",
            "timeout": 30
          }
        ]
      }
    ]
  }
}
"#;
            let codex_snippet = r#"# OpenAI Codex (hooks/hooks.json)
{
  "description": "Run deterministic deslop checks before finishing a turn in repos with [gate].stop_gate = true.",
  "hooks": {
    "Stop": [
      {
        "hooks": [
          {
            "type": "command",
            "command": "deslop hook stop-gate",
            "timeout": 30,
            "statusMessage": "Running deslop Stop-Gate..."
          }
        ]
      }
    ]
  }
}
"#;
            match client {
                HookClientFilter::Claude => write_out(claude_snippet),
                HookClientFilter::Codex => write_out(codex_snippet),
                HookClientFilter::All => {
                    write_out(claude_snippet);
                    write_out("\n");
                    write_out(codex_snippet);
                }
            }
            0
        }
    }
}

fn read_piped_stdin_bounded() -> Option<String> {
    let stdin = std::io::stdin();
    if stdin.is_terminal() {
        return None;
    }
    let mut buf = Vec::new();
    let mut handle = stdin.lock().take(MAX_HOOK_STDIN_BYTES);
    handle.read_to_end(&mut buf).ok()?;
    String::from_utf8(buf).ok()
}
