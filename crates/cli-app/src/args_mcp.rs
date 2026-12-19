//! Shared CLI output flag, flag-error helpers, and `deslop mcp` subcommand parser.

/// Output encoding for subcommands supporting human text or structured JSON.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CliOutput {
    /// Human-readable terminal text.
    Human,
    /// Structured RFC-8259 JSON.
    Json,
}

/// Whether `deslop gate` fails with exit code 2 when the emitted receipt is `TAINTED`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TaintPolicy {
    /// Exit solely based on executed step results and `--strict`.
    Allow,
    /// Exit 2 whenever `receipt.tainted` is true.
    Reject,
}

/// Target MCP client config format for `deslop mcp print`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum McpClientFilter {
    Claude,
    Codex,
    Cursor,
    Antigravity,
    All,
}

/// Target provider for `deslop mcp install|uninstall`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum McpProvider {
    Claude,
    Codex,
    Cursor,
    Antigravity,
    All,
}

/// Claude Code MCP registration scope.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum McpScope {
    User,
    Project,
    Local,
}

impl McpScope {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Project => "project",
            Self::Local => "local",
        }
    }
}

/// Whether `deslop mcp install|uninstall` executes or prints commands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum McpDryRun {
    Execute,
    DryRun,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum McpMutateVerb {
    Install,
    Uninstall,
}

/// Parsed `deslop mcp` action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum McpAction {
    Serve,
    Print {
        client: McpClientFilter,
    },
    Status {
        output: CliOutput,
    },
    Install {
        provider: McpProvider,
        scope: McpScope,
        dry_run: McpDryRun,
        output: CliOutput,
    },
    Uninstall {
        provider: McpProvider,
        scope: McpScope,
        dry_run: McpDryRun,
        output: CliOutput,
    },
}

pub(crate) fn parse_mcp_args(args: &[String]) -> Result<McpAction, String> {
    let Some(first) = args.first().map(String::as_str) else {
        return Ok(McpAction::Serve);
    };
    let rest = &args[1..];
    match first {
        "serve" => {
            if let Some(bad) = rest.first() {
                return Err(unknown_flag("mcp", bad));
            }
            Ok(McpAction::Serve)
        }
        "print" => parse_mcp_print(rest),
        "status" => parse_mcp_status(rest),
        "install" => parse_mcp_mutate(rest, McpMutateVerb::Install),
        "uninstall" => parse_mcp_mutate(rest, McpMutateVerb::Uninstall),
        bad => Err(format!(
            "Unknown `mcp` subcommand or option '{bad}'. Expected `serve`, `print`, `status`, `install`, or `uninstall`. Run `deslop mcp --help`."
        )),
    }
}

fn parse_mcp_print(args: &[String]) -> Result<McpAction, String> {
    let mut client = McpClientFilter::All;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--client" => {
                let raw = req_val(args, &mut i, "--client", "mcp")?;
                client = match raw.to_ascii_lowercase().as_str() {
                    "claude" | "claude-code" => McpClientFilter::Claude,
                    "codex" => McpClientFilter::Codex,
                    "cursor" => McpClientFilter::Cursor,
                    "antigravity" => McpClientFilter::Antigravity,
                    "all" => McpClientFilter::All,
                    other => {
                        return Err(format!(
                            "Unknown MCP client '{other}' for `--client`. Expected: claude, codex, cursor, antigravity, or all."
                        ));
                    }
                };
            }
            bad => return Err(unknown_flag("mcp", bad)),
        }
        i += 1;
    }
    Ok(McpAction::Print { client })
}

fn parse_mcp_status(args: &[String]) -> Result<McpAction, String> {
    let mut output = CliOutput::Human;
    for arg in args {
        match arg.as_str() {
            "--json" => output = CliOutput::Json,
            bad => return Err(unknown_flag("mcp", bad)),
        }
    }
    Ok(McpAction::Status { output })
}

fn parse_mcp_mutate(args: &[String], verb: McpMutateVerb) -> Result<McpAction, String> {
    let mut provider: Option<McpProvider> = None;
    let mut scope = McpScope::User;
    let mut dry_run = McpDryRun::Execute;
    let mut output = CliOutput::Human;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--provider" => {
                let raw = req_val(args, &mut i, "--provider", "mcp")?;
                provider = Some(match raw.to_ascii_lowercase().as_str() {
                    "claude" | "claude-code" => McpProvider::Claude,
                    "codex" => McpProvider::Codex,
                    "cursor" => McpProvider::Cursor,
                    "antigravity" => McpProvider::Antigravity,
                    "all" | "both" => McpProvider::All,
                    other => {
                        return Err(format!(
                            "Unknown provider '{other}' for `--provider`. Expected: claude, codex, cursor, antigravity, or all."
                        ));
                    }
                });
            }
            "--scope" => {
                let raw = req_val(args, &mut i, "--scope", "mcp")?;
                scope = match raw.to_ascii_lowercase().as_str() {
                    "user" => McpScope::User,
                    "project" => McpScope::Project,
                    "local" => McpScope::Local,
                    other => {
                        return Err(format!(
                            "Unknown scope '{other}' for `--scope`. Expected: user, project, or local."
                        ));
                    }
                };
            }
            "--dry-run" => dry_run = McpDryRun::DryRun,
            "--json" => output = CliOutput::Json,
            bad => return Err(unknown_flag("mcp", bad)),
        }
        i += 1;
    }

    let chosen = provider.ok_or_else(|| {
        "Missing required `--provider <claude|codex|cursor|antigravity|all>`. Pass `--dry-run` to preview the exact registration commands or config changes first."
            .to_string()
    })?;

    match verb {
        McpMutateVerb::Install => Ok(McpAction::Install {
            provider: chosen,
            scope,
            dry_run,
            output,
        }),
        McpMutateVerb::Uninstall => Ok(McpAction::Uninstall {
            provider: chosen,
            scope,
            dry_run,
            output,
        }),
    }
}

pub(crate) fn req_val<'a>(
    args: &'a [String],
    idx: &mut usize,
    flag: &str,
    subcmd: &str,
) -> Result<&'a str, String> {
    let next_idx = *idx + 1;
    let val = args.get(next_idx).ok_or_else(|| {
        format!(
            "Option `{flag}` requires a value. Run `deslop {subcmd} --help` to see expected arguments."
        )
    })?;
    *idx = next_idx;
    Ok(val.as_str())
}

pub(crate) fn unknown_flag(subcmd: &str, flag: &str) -> String {
    format!(
        "Unknown option `{flag}` for `deslop {subcmd}`. Run `deslop {subcmd} --help` to see valid options."
    )
}
