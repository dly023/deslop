//! Native fast agent `Stop-Gate` hook runner with anti-infinite-loop session state machine.
//!
// NOTICE: Stop-Gate policy state machine adapted from alint-dev/alint:
// https://github.com/alint-dev/alint/blob/d3514910a89b29383aa729ef8e4aa06684bc586b/plugins/codex-plugin-alint/src/policy.ts#L1-L104

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use core_contract::config::load_repo_config;
use core_contract::hash::fnv1a_64_hex;
use core_contract::types::{Finding, Severity, StopGateMode, StrictMode};
use core_io::atomic_write;
use core_scanner::git_diff::collect_git_changes;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::pack::LanguagePack;
use crate::runner::{CheckOptions, ScanScope, run_check};

const MAX_DISPLAYED_FINDINGS: usize = 15;
const STATE_SCHEMA_VERSION: u32 = 1;

/// Whether `run_stop_gate` honors `[gate].stop_gate` in `deslop.toml` or runs unconditionally.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopGateActivation {
    /// Return `{}` silently unless `deslop.toml` sets `[gate].stop_gate = true`.
    RespectConfig,
    /// Run even when `[gate].stop_gate` is unset or false.
    ForceEnable,
}

/// Optional JSON payload piped on stdin by Claude Code or Codex `Stop` hooks.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct StopHookInput {
    /// Active working directory reported by the host agent.
    pub cwd: Option<String>,
    /// Host agent session identifier isolating round counters.
    pub session_id: Option<String>,
    /// Hook event name (`Stop`).
    pub hook_event_name: Option<String>,
    /// Whether this invocation is already inside a retry triggered by a previous `Stop` block.
    pub stop_hook_active: Option<bool>,
    /// Optional host turn identifier.
    pub turn_id: Option<String>,
}

/// Execution parameters for `deslop hook stop-gate`.
#[derive(Debug, Clone)]
pub struct StopGateOptions {
    /// Explicit CLI `--cwd` override (`None` falls back to stdin `cwd`, then `.`).
    pub cwd_override: Option<PathBuf>,
    /// Explicit CLI `--session-id` override (`None` falls back to stdin `session_id`, then `"default"`).
    pub session_id_override: Option<String>,
    /// Scope checked when the gate runs (defaults to `ScanScope::ChangedLines`).
    pub scope: ScanScope,
    /// Whether warnings also block the turn.
    pub strict: StrictMode,
    /// Honor `deslop.toml` opt-in or force execution.
    pub activation: StopGateActivation,
    /// Optional override for `[gate].stop_gate_max_rounds`.
    pub max_rounds_override: Option<u32>,
    /// External directory storing session state JSON outside the repository working tree.
    pub state_dir: PathBuf,
}

/// Persisted session state preventing infinite Stop-Gate loops.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct StopGateState {
    schema_version: u32,
    rounds: u32,
    runtime_failures: u32,
    last_findings_hash: Option<String>,
    last_warnings_hash: Option<String>,
}

/// Structured hook response serialized to stdout as a single JSON line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StopHookDecision {
    /// Allow the agent turn to finish with no noise (`{}`).
    AllowSilent,
    /// Allow the turn to finish while surfacing a non-blocking `systemMessage`.
    AllowWithMessage(String),
    /// Block the turn so the agent fixes genuine findings in its changes.
    Block(String),
}

impl StopHookDecision {
    /// Encodes the decision into the Claude Code / Codex `Stop` hook JSON contract.
    #[must_use]
    pub fn to_json_value(&self) -> Value {
        match self {
            Self::AllowSilent => json!({}),
            Self::AllowWithMessage(msg) => json!({ "systemMessage": msg }),
            Self::Block(reason) => json!({ "decision": "block", "reason": reason }),
        }
    }
}

/// Resolves the default external Stop-Gate state directory outside any repository tree.
#[must_use]
pub fn default_stop_gate_state_dir() -> PathBuf {
    if let Some(xdg) = std::env::var_os("XDG_STATE_HOME").filter(|v| !v.is_empty()) {
        return PathBuf::from(xdg).join("deslop/stop-gate");
    }
    if let Some(home) = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .filter(|v| !v.is_empty())
    {
        return PathBuf::from(home).join(".local/state/deslop/stop-gate");
    }
    std::env::temp_dir().join("deslop-stop-gate")
}

/// Evaluates `deslop` checks for a host agent `Stop` hook and updates anti-loop session state.
#[must_use]
pub fn run_stop_gate(
    opts: &StopGateOptions,
    stdin_json: Option<&str>,
    packs: &[&dyn LanguagePack],
) -> StopHookDecision {
    let input = stdin_json
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .and_then(|s| serde_json::from_str::<StopHookInput>(s).ok())
        .unwrap_or_default();

    let root = opts
        .cwd_override
        .clone()
        .or_else(|| {
            input
                .cwd
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .map(PathBuf::from)
        })
        .unwrap_or_else(|| PathBuf::from("."));

    let session_raw = opts
        .session_id_override
        .as_deref()
        .or(input.session_id.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("default");

    let state_path = session_state_path(&opts.state_dir, &root, session_raw);
    let mut state = load_state(&state_path);

    let config = match load_repo_config(&root) {
        Ok(cfg) => cfg,
        Err(err) => {
            return handle_runtime_failure(&state_path, &mut state, &err);
        }
    };

    if opts.activation == StopGateActivation::RespectConfig
        && config.stop_gate == StopGateMode::Disabled
    {
        let reset = StopGateState {
            schema_version: STATE_SCHEMA_VERSION,
            ..StopGateState::default()
        };
        save_state(&state_path, &reset);
        return StopHookDecision::AllowSilent;
    }

    if opts.scope != ScanScope::FullRepo {
        match collect_git_changes(&root, None) {
            Ok(Some(map)) if map.is_empty() => {
                state.rounds = 0;
                state.last_findings_hash = None;
                state.last_warnings_hash = None;
                state.runtime_failures = 0;
                save_state(&state_path, &state);
                return StopHookDecision::AllowSilent;
            }
            Ok(_) => {}
            Err(err) => return handle_runtime_failure(&state_path, &mut state, &err),
        }
    }

    let mut check_opts = CheckOptions::default_now();
    check_opts.scope = opts.scope;
    let report = match run_check(&root, &check_opts, packs) {
        Ok(rep) => rep,
        Err(err) => return handle_runtime_failure(&state_path, &mut state, &err),
    };

    let blocking: Vec<&Finding> = report
        .findings
        .iter()
        .filter(|f| opts.strict == StrictMode::Strict || f.severity == Severity::Error)
        .collect();
    let max_rounds = opts
        .max_rounds_override
        .unwrap_or(config.stop_gate_max_rounds)
        .max(1);

    if blocking.is_empty() {
        let warnings: Vec<&Finding> = report
            .findings
            .iter()
            .filter(|f| f.severity == Severity::Warning)
            .collect();
        state.rounds = 0;
        state.last_findings_hash = None;
        state.runtime_failures = 0;
        if warnings.is_empty() {
            state.last_warnings_hash = None;
            save_state(&state_path, &state);
            return StopHookDecision::AllowSilent;
        }
        let warn_hash = hash_findings(&warnings);
        let already_seen = state.last_warnings_hash.as_deref() == Some(warn_hash.as_str());
        state.last_warnings_hash = Some(warn_hash);
        save_state(&state_path, &state);
        if already_seen {
            return StopHookDecision::AllowSilent;
        }
        let msg = format!(
            "deslop stop-gate: 0 error(s), {} warning(s). Allowing turn to finish.\n{}",
            warnings.len(),
            format_findings_list(&warnings)
        );
        return StopHookDecision::AllowWithMessage(msg);
    }

    let findings_hash = hash_findings(&blocking);
    let repeated = state.last_findings_hash.as_deref() == Some(findings_hash.as_str());
    state.rounds = state.rounds.saturating_add(1);
    state.last_findings_hash = Some(findings_hash);
    state.last_warnings_hash = None;
    state.runtime_failures = 0;
    let current_round = state.rounds;
    save_state(&state_path, &state);

    let summary = format_findings_list(&blocking);
    if repeated {
        return StopHookDecision::AllowWithMessage(format!(
            "deslop stop-gate: The same {} finding(s) remain unchanged from the previous round; allowing this turn to finish to avoid looping.\n{summary}",
            blocking.len()
        ));
    }
    if current_round >= max_rounds {
        return StopHookDecision::AllowWithMessage(format!(
            "deslop stop-gate: Reached max rounds ({max_rounds}) with {} finding(s) remaining; allowing this turn to finish.\n{summary}",
            blocking.len()
        ));
    }

    StopHookDecision::Block(format!(
        "deslop stop-gate (round {current_round}/{max_rounds}): {} finding(s) detected.\n{summary}\nFix genuine issues in your current changes. Do NOT silence findings by deleting tests, adding bare suppressions, or weakening deslop.toml. If remaining findings are pre-existing or intentional, leave them unchanged and stop-gate will allow your next turn to finish.",
        blocking.len()
    ))
}

fn handle_runtime_failure(
    state_path: &Path,
    state: &mut StopGateState,
    err: &str,
) -> StopHookDecision {
    state.last_findings_hash = None;
    state.runtime_failures = state.runtime_failures.saturating_add(1);
    let failures = state.runtime_failures;
    save_state(state_path, state);
    let msg = format!(
        "deslop stop-gate runtime error: {err}\nInspect your configuration or Git state and fix the error."
    );
    if failures == 1 {
        StopHookDecision::Block(msg)
    } else {
        StopHookDecision::AllowWithMessage(format!(
            "{msg} (Repeated failure — allowing this turn to finish.)"
        ))
    }
}

fn hash_findings(findings: &[&Finding]) -> String {
    let mut parts: Vec<String> = findings
        .iter()
        .map(|f| {
            format!(
                "{}|{}|{}|{}|{}",
                f.rule_id,
                f.file,
                f.line,
                f.severity.as_str(),
                f.what
            )
        })
        .collect();
    parts.sort();
    let joined = parts.join("\n");
    fnv1a_64_hex(joined.as_bytes())
}

fn format_findings_list(findings: &[&Finding]) -> String {
    let mut out = String::new();
    for f in findings.iter().take(MAX_DISPLAYED_FINDINGS) {
        let _ = writeln!(
            out,
            "- {}:{} [{}] {} | Fix: {}",
            f.file, f.line, f.rule_id, f.what, f.fix
        );
    }
    if findings.len() > MAX_DISPLAYED_FINDINGS {
        let rest = findings.len() - MAX_DISPLAYED_FINDINGS;
        let _ = writeln!(out, "- ... and {rest} more finding(s).");
    }
    out
}

fn session_state_path(state_dir: &Path, root: &Path, session_raw: &str) -> PathBuf {
    let canonical = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let repo_key = fnv1a_64_hex(canonical.to_string_lossy().as_bytes());
    let safe_session = if session_raw != "."
        && session_raw != ".."
        && session_raw
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
    {
        session_raw.to_string()
    } else {
        format!("s-{}", fnv1a_64_hex(session_raw.as_bytes()))
    };
    state_dir
        .join(repo_key)
        .join(format!("{safe_session}.json"))
}

fn load_state(path: &Path) -> StopGateState {
    let Ok(raw) = fs::read_to_string(path) else {
        return StopGateState {
            schema_version: STATE_SCHEMA_VERSION,
            ..StopGateState::default()
        };
    };
    serde_json::from_str(&raw).unwrap_or_else(|_| StopGateState {
        schema_version: STATE_SCHEMA_VERSION,
        ..StopGateState::default()
    })
}

fn save_state(path: &Path, state: &StopGateState) {
    if let Ok(json) = serde_json::to_string_pretty(state) {
        let _ = atomic_write(path, format!("{json}\n").as_bytes());
    }
}

#[cfg(test)]
#[path = "stop_gate_tests.rs"]
mod tests;
