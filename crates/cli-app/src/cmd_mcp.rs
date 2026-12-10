//! CLI handlers for `deslop mcp` (`serve`, `print`, `status`, `install`, `uninstall`).

use std::collections::BTreeMap;
use std::path::Path;

use core_contract::json::{JsonStyle, Value, to_json_string};
use core_io::{probe_tool, run_command_bounded};
use core_runner::pack::LanguagePack;

use crate::args_mcp::{CliOutput, McpAction, McpClientFilter, McpDryRun, McpProvider, McpScope};
use crate::help::all_help_pages;
use crate::io_out::{write_err, write_out};

#[derive(Clone, Copy, PartialEq, Eq)]
enum McpMutateOp {
    Install,
    Uninstall,
}

pub(crate) fn handle_mcp_action(action: McpAction, packs: &[&dyn LanguagePack]) -> i32 {
    match action {
        McpAction::Serve => match mcp_server::run_stdio_server(packs, all_help_pages()) {
            Ok(()) => 0,
            Err(err) => {
                write_err(&format!("MCP server error: {err}\n"));
                1
            }
        },
        McpAction::Print { client } => handle_mcp_print(client),
        McpAction::Status { output } => handle_mcp_status(output),
        McpAction::Install {
            provider,
            scope,
            dry_run,
            output,
        } => handle_mcp_mutate(provider, scope, McpMutateOp::Install, dry_run, output),
        McpAction::Uninstall {
            provider,
            scope,
            dry_run,
            output,
        } => handle_mcp_mutate(provider, scope, McpMutateOp::Uninstall, dry_run, output),
    }
}

fn resolved_exe_path() -> String {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.to_str().map(ToString::to_string))
        .unwrap_or_else(|| "deslop".to_string())
}

fn handle_mcp_print(client: McpClientFilter) -> i32 {
    let exe = resolved_exe_path();
    let json_snippet = format!(
        "{{\n  \"mcpServers\": {{\n    \"deslop\": {{\n      \"type\": \"stdio\",\n      \"command\": \"{exe}\",\n      \"args\": [\"mcp\"]\n    }}\n  }}\n}}\n"
    );
    let codex_snippet = format!("[mcp_servers.deslop]\ncommand = \"{exe}\"\nargs = [\"mcp\"]\n");

    match client {
        McpClientFilter::Claude => {
            write_out("# Claude Code (.mcp.json or ~/.claude.json)\n");
            write_out(&json_snippet);
        }
        McpClientFilter::Cursor => {
            write_out("# Cursor (.cursor/mcp.json)\n");
            write_out(&json_snippet);
        }
        McpClientFilter::Antigravity => {
            write_out("# Antigravity (~/.gemini/antigravity/mcp_config.json)\n");
            write_out(&json_snippet);
        }
        McpClientFilter::Codex => {
            write_out("# OpenAI Codex (~/.codex/config.toml)\n");
            write_out(&codex_snippet);
        }
        McpClientFilter::All => {
            write_out("# Claude Code (.mcp.json) / Cursor (.cursor/mcp.json) / Antigravity\n");
            write_out(&json_snippet);
            write_out("\n# OpenAI Codex (~/.codex/config.toml)\n");
            write_out(&codex_snippet);
        }
    }
    0
}

fn handle_mcp_status(output: CliOutput) -> i32 {
    let cwd = Path::new(".");
    let providers = [
        ("claude", &["mcp", "get", "deslop"][..]),
        ("codex", &["mcp", "get", "deslop"][..]),
    ];
    let mut rows = Vec::new();
    let mut text = String::from("=== MCP Registration Status ===\n");
    for (cli, args) in providers {
        let installed = probe_tool(cli, "--version", cwd).is_some();
        let (state, detail) = if !installed {
            ("cli-missing", format!("`{cli}` CLI not found on PATH"))
        } else {
            match run_command_bounded(cli, args, cwd, 5_000) {
                Ok(out) if out.exit_code == Some(0) => {
                    ("registered", "deslop MCP server is registered".to_string())
                }
                Ok(_) => (
                    "not-registered",
                    format!(
                        "not registered in `{cli}` (run `deslop mcp install --provider {cli}`)"
                    ),
                ),
                Err(err) => ("error", err),
            }
        };
        text.push_str(&format!("  {cli:<8}: {state} ({detail})\n"));
        let mut m = BTreeMap::new();
        m.insert("provider".to_string(), Value::Str(cli.to_string()));
        m.insert("status".to_string(), Value::Str(state.to_string()));
        m.insert("detail".to_string(), Value::Str(detail));
        rows.push(Value::Object(m));
    }

    if output == CliOutput::Json {
        let mut obj = BTreeMap::new();
        obj.insert("providers".to_string(), Value::Array(rows));
        write_out(&to_json_string(&Value::Object(obj), JsonStyle::Pretty));
    } else {
        write_out(&text);
    }
    0
}

fn handle_mcp_mutate(
    provider: McpProvider,
    scope: McpScope,
    op: McpMutateOp,
    dry_run: McpDryRun,
    output: CliOutput,
) -> i32 {
    let exe = resolved_exe_path();
    let cwd = Path::new(".");
    let targets: &[&str] = match provider {
        McpProvider::Claude => &["claude"],
        McpProvider::Codex => &["codex"],
        McpProvider::All => &["claude", "codex"],
    };

    let mut results = Vec::new();
    let mut any_error = false;
    let mut text = String::new();

    for &cli in targets {
        let cmd_args: Vec<String> = match (cli, op) {
            ("claude", McpMutateOp::Install) => vec![
                "mcp".to_string(),
                "add".to_string(),
                "--scope".to_string(),
                scope.as_str().to_string(),
                "deslop".to_string(),
                "--".to_string(),
                exe.clone(),
                "mcp".to_string(),
            ],
            ("claude", McpMutateOp::Uninstall) => vec![
                "mcp".to_string(),
                "remove".to_string(),
                "--scope".to_string(),
                scope.as_str().to_string(),
                "deslop".to_string(),
            ],
            ("codex", McpMutateOp::Install) => vec![
                "mcp".to_string(),
                "add".to_string(),
                "deslop".to_string(),
                "--".to_string(),
                exe.clone(),
                "mcp".to_string(),
            ],
            _ => vec![
                "mcp".to_string(),
                "remove".to_string(),
                "deslop".to_string(),
            ],
        };
        let rendered_cmd = format!("{cli} {}", cmd_args.join(" "));
        let (status, detail) = if dry_run == McpDryRun::DryRun {
            ("dry-run", rendered_cmd.clone())
        } else if probe_tool(cli, "--version", cwd).is_none() {
            (
                "skipped",
                format!("`{cli}` CLI not found on PATH (command would be: `{rendered_cmd}`)"),
            )
        } else {
            let refs: Vec<&str> = cmd_args.iter().map(String::as_str).collect();
            match run_command_bounded(cli, &refs, cwd, 10_000) {
                Ok(out) if out.exit_code == Some(0) => ("ok", rendered_cmd.clone()),
                Ok(out) => {
                    any_error = true;
                    let msg = out.stderr.trim();
                    (
                        "failed",
                        if msg.is_empty() {
                            format!("`{rendered_cmd}` exited with {:?}", out.exit_code)
                        } else {
                            msg.to_string()
                        },
                    )
                }
                Err(err) => {
                    any_error = true;
                    ("failed", err)
                }
            }
        };

        text.push_str(&format!("[{status}] {cli}: {detail}\n"));
        let mut m = BTreeMap::new();
        m.insert("provider".to_string(), Value::Str(cli.to_string()));
        m.insert("status".to_string(), Value::Str(status.to_string()));
        m.insert("command".to_string(), Value::Str(rendered_cmd));
        m.insert("detail".to_string(), Value::Str(detail));
        results.push(Value::Object(m));
    }

    if output == CliOutput::Json {
        let mut obj = BTreeMap::new();
        obj.insert(
            "dry_run".to_string(),
            Value::Bool(dry_run == McpDryRun::DryRun),
        );
        obj.insert("results".to_string(), Value::Array(results));
        write_out(&to_json_string(&Value::Object(obj), JsonStyle::Pretty));
    } else {
        write_out(&text);
    }
    if any_error { 1 } else { 0 }
}
