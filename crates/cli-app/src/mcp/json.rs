//! Non-destructive atomic JSON config management for Cursor and Antigravity MCP servers.

use std::fs;
use std::path::{Path, PathBuf};

use core_io::atomic_write;
use serde_json::{Map, Value, json};

use crate::args_mcp::{McpDryRun, McpScope};

/// JSON-configured MCP client managed directly on disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum JsonMcpClient {
    Cursor,
    Antigravity,
}

impl JsonMcpClient {
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Cursor => "cursor",
            Self::Antigravity => "antigravity",
        }
    }
}

/// Operation applied to a JSON MCP client configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum JsonMcpOp {
    Install,
    Uninstall,
}

/// Whether `--provider all` skips JSON clients whose parent config directory is absent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MissingParentPolicy {
    Create,
    SkipWhenAbsent,
}

/// Result row emitted by JSON MCP status or mutation handlers.
pub(crate) struct JsonMcpOutcome {
    pub(crate) status: &'static str,
    pub(crate) target: String,
    pub(crate) detail: String,
    pub(crate) is_error: bool,
}

fn user_home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

pub(crate) fn resolve_config_path(
    client: JsonMcpClient,
    scope: McpScope,
    cwd: &Path,
) -> Option<(PathBuf, bool)> {
    let env_key = match client {
        JsonMcpClient::Cursor => "DESLOP_CURSOR_MCP_CONFIG",
        JsonMcpClient::Antigravity => "DESLOP_ANTIGRAVITY_MCP_CONFIG",
    };
    if let Some(override_path) = std::env::var_os(env_key).filter(|v| !v.is_empty()) {
        return Some((PathBuf::from(override_path), true));
    }
    match (client, scope) {
        (JsonMcpClient::Cursor, McpScope::Project | McpScope::Local) => {
            Some((cwd.join(".cursor/mcp.json"), false))
        }
        (JsonMcpClient::Cursor, McpScope::User) => {
            Some((user_home_dir()?.join(".cursor/mcp.json"), false))
        }
        (JsonMcpClient::Antigravity, _) => Some((
            user_home_dir()?.join(".gemini/antigravity/mcp_config.json"),
            false,
        )),
    }
}

pub(crate) fn inspect_json_mcp_status(
    client: JsonMcpClient,
    scope: McpScope,
    cwd: &Path,
) -> JsonMcpOutcome {
    let provider = client.name();
    let Some((path, _overridden)) = resolve_config_path(client, scope, cwd) else {
        return JsonMcpOutcome {
            status: "cli-missing",
            target: String::new(),
            detail: format!("HOME directory not set; cannot locate `{provider}` MCP config"),
            is_error: false,
        };
    };
    let target = path.display().to_string();
    if !path.is_file() {
        return JsonMcpOutcome {
            status: "not-registered",
            target: target.clone(),
            detail: format!(
                "not registered in '{target}' (run `deslop mcp install --provider {provider}`)"
            ),
            is_error: false,
        };
    }
    match read_json_object(&path) {
        Ok(root) => {
            let registered = root
                .get("mcpServers")
                .and_then(Value::as_object)
                .is_some_and(|servers| servers.contains_key("deslop"));
            if registered {
                JsonMcpOutcome {
                    status: "registered",
                    target: target.clone(),
                    detail: format!("deslop MCP server is registered in '{target}'"),
                    is_error: false,
                }
            } else {
                JsonMcpOutcome {
                    status: "not-registered",
                    target: target.clone(),
                    detail: format!(
                        "not registered in '{target}' (run `deslop mcp install --provider {provider}`)"
                    ),
                    is_error: false,
                }
            }
        }
        Err(err) => JsonMcpOutcome {
            status: "error",
            target,
            detail: err,
            is_error: true,
        },
    }
}

pub(crate) fn mutate_json_mcp_config(
    client: JsonMcpClient,
    scope: McpScope,
    op: JsonMcpOp,
    dry_run: McpDryRun,
    missing_parent: MissingParentPolicy,
    exe: &str,
    cwd: &Path,
) -> JsonMcpOutcome {
    let provider = client.name();
    let Some((path, overridden)) = resolve_config_path(client, scope, cwd) else {
        return JsonMcpOutcome {
            status: "skipped",
            target: String::new(),
            detail: format!("HOME directory not set; skipped `{provider}` MCP config update"),
            is_error: false,
        };
    };
    let target = path.display().to_string();
    let action_desc = match op {
        JsonMcpOp::Install => format!("write mcpServers.deslop in {target}"),
        JsonMcpOp::Uninstall => format!("remove mcpServers.deslop from {target}"),
    };
    if dry_run == McpDryRun::DryRun {
        return JsonMcpOutcome {
            status: "dry-run",
            target: action_desc.clone(),
            detail: action_desc,
            is_error: false,
        };
    }

    if missing_parent == MissingParentPolicy::SkipWhenAbsent
        && !overridden
        && !path.is_file()
        && !path.parent().is_some_and(Path::is_dir)
    {
        return JsonMcpOutcome {
            status: "skipped",
            target: action_desc,
            detail: format!("`{provider}` config directory not found for '{target}'"),
            is_error: false,
        };
    }

    match op {
        JsonMcpOp::Install => apply_install(&path, &target, &action_desc, exe),
        JsonMcpOp::Uninstall => apply_uninstall(&path, &target, &action_desc),
    }
}

fn apply_install(path: &Path, target: &str, action_desc: &str, exe: &str) -> JsonMcpOutcome {
    let mut root = if path.is_file() {
        match read_json_object(path) {
            Ok(obj) => obj,
            Err(err) => {
                return JsonMcpOutcome {
                    status: "failed",
                    target: action_desc.to_string(),
                    detail: err,
                    is_error: true,
                };
            }
        }
    } else {
        Map::new()
    };

    let servers = root
        .entry("mcpServers".to_string())
        .or_insert_with(|| Value::Object(Map::new()));
    let Some(servers_obj) = servers.as_object_mut() else {
        return JsonMcpOutcome {
            status: "failed",
            target: action_desc.to_string(),
            detail: format!(
                "Existing '{target}' has a non-object `mcpServers` field; refusing to overwrite it."
            ),
            is_error: true,
        };
    };
    servers_obj.insert(
        "deslop".to_string(),
        json!({
            "type": "stdio",
            "command": exe,
            "args": ["mcp"],
        }),
    );

    let serialized = match serde_json::to_string_pretty(&Value::Object(root)) {
        Ok(s) => format!("{s}\n"),
        Err(err) => {
            return JsonMcpOutcome {
                status: "failed",
                target: action_desc.to_string(),
                detail: format!("Could not serialize MCP config JSON: {err}"),
                is_error: true,
            };
        }
    };
    match atomic_write(path, serialized.as_bytes()) {
        Ok(()) => JsonMcpOutcome {
            status: "ok",
            target: action_desc.to_string(),
            detail: format!("updated '{target}'"),
            is_error: false,
        },
        Err(err) => JsonMcpOutcome {
            status: "failed",
            target: action_desc.to_string(),
            detail: format!("Could not write '{target}': {err}"),
            is_error: true,
        },
    }
}

fn apply_uninstall(path: &Path, target: &str, action_desc: &str) -> JsonMcpOutcome {
    if !path.is_file() {
        return JsonMcpOutcome {
            status: "ok",
            target: action_desc.to_string(),
            detail: format!("already absent ('{target}' does not exist)"),
            is_error: false,
        };
    }
    let mut root = match read_json_object(path) {
        Ok(obj) => obj,
        Err(err) => {
            return JsonMcpOutcome {
                status: "failed",
                target: action_desc.to_string(),
                detail: err,
                is_error: true,
            };
        }
    };
    let removed = root
        .get_mut("mcpServers")
        .and_then(Value::as_object_mut)
        .and_then(|servers| servers.remove("deslop"))
        .is_some();
    if !removed {
        return JsonMcpOutcome {
            status: "ok",
            target: action_desc.to_string(),
            detail: format!("already absent from '{target}'"),
            is_error: false,
        };
    }
    let serialized = match serde_json::to_string_pretty(&Value::Object(root)) {
        Ok(s) => format!("{s}\n"),
        Err(err) => {
            return JsonMcpOutcome {
                status: "failed",
                target: action_desc.to_string(),
                detail: format!("Could not serialize MCP config JSON: {err}"),
                is_error: true,
            };
        }
    };
    match atomic_write(path, serialized.as_bytes()) {
        Ok(()) => JsonMcpOutcome {
            status: "ok",
            target: action_desc.to_string(),
            detail: format!("removed deslop entry from '{target}'"),
            is_error: false,
        },
        Err(err) => JsonMcpOutcome {
            status: "failed",
            target: action_desc.to_string(),
            detail: format!("Could not write '{target}': {err}"),
            is_error: true,
        },
    }
}

fn read_json_object(path: &Path) -> Result<Map<String, Value>, String> {
    let raw = fs::read_to_string(path)
        .map_err(|err| format!("Could not read '{}': {err}.", path.display()))?;
    let val: Value = serde_json::from_str(&raw)
        .map_err(|err| format!("Malformed JSON in '{}': {err}.", path.display()))?;
    val.as_object()
        .cloned()
        .ok_or_else(|| format!("Expected a top-level JSON object in '{}'.", path.display()))
}
