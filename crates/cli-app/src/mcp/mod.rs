//! CLI handlers for `deslop mcp` (`serve`, `print`, `status`, `install`, `uninstall`).

use std::path::Path;

use core_io::{probe_tool, run_command_bounded};
use core_runner::pack::LanguagePack;
use serde_json::json;

use crate::args_mcp::{CliOutput, McpAction, McpClientFilter, McpDryRun, McpProvider, McpScope};
use crate::help::all_help_pages;
use crate::io_out::{write_err, write_out};
mod json;

use self::json::{
    JsonMcpClient, JsonMcpOp, MissingParentPolicy, inspect_json_mcp_status, mutate_json_mcp_config,
};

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
        text.push_str(&format!("  {cli:<12}: {state} ({detail})\n"));
        rows.push(json!({
            "provider": cli,
            "status": state,
            "detail": detail,
        }));
    }

    for client in [JsonMcpClient::Cursor, JsonMcpClient::Antigravity] {
        let name = client.name();
        let outcome = inspect_json_mcp_status(client, McpScope::User, cwd);
        text.push_str(&format!(
            "  {name:<12}: {} ({})\n",
            outcome.status, outcome.detail
        ));
        rows.push(json!({
            "provider": name,
            "status": outcome.status,
            "detail": outcome.detail,
        }));
    }

    if output == CliOutput::Json {
        let obj = json!({ "providers": rows });
        write_out(&format!("{obj:#}\n"));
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
        McpProvider::Cursor => &["cursor"],
        McpProvider::Antigravity => &["antigravity"],
        McpProvider::All => &["claude", "codex", "cursor", "antigravity"],
    };
    let missing_parent = if provider == McpProvider::All {
        MissingParentPolicy::SkipWhenAbsent
    } else {
        MissingParentPolicy::Create
    };
    let json_op = match op {
        McpMutateOp::Install => JsonMcpOp::Install,
        McpMutateOp::Uninstall => JsonMcpOp::Uninstall,
    };

    let mut results = Vec::new();
    let mut any_error = false;
    let mut text = String::new();

    for &cli in targets {
        if let Some(json_client) = match cli {
            "cursor" => Some(JsonMcpClient::Cursor),
            "antigravity" => Some(JsonMcpClient::Antigravity),
            _ => None,
        } {
            let outcome = mutate_json_mcp_config(
                json_client,
                scope,
                json_op,
                dry_run,
                missing_parent,
                &exe,
                cwd,
            );
            if outcome.is_error {
                any_error = true;
            }
            text.push_str(&format!("[{}] {cli}: {}\n", outcome.status, outcome.detail));
            results.push(json!({
                "provider": cli,
                "status": outcome.status,
                "command": outcome.target,
                "detail": outcome.detail,
            }));
            continue;
        }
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
        results.push(json!({
            "provider": cli,
            "status": status,
            "command": rendered_cmd,
            "detail": detail,
        }));
    }

    if output == CliOutput::Json {
        let obj = json!({
            "dry_run": dry_run == McpDryRun::DryRun,
            "results": results,
        });
        write_out(&format!("{obj:#}\n"));
    } else {
        write_out(&text);
    }
    if any_error { 1 } else { 0 }
}
