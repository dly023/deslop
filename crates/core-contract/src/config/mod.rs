//! Parser for repository-level `deslop.toml` settings backed by `toml` + `serde`.

mod sections;

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde::Deserialize;

use self::sections::{
    RawGateSection, RawGoSection, RawRustSection, RawTsSection, RawWireSection,
    merge_rust_features, merge_unique_strings, resolve_gate_timeout_ms,
    resolve_optional_nonempty_list, resolve_stop_gate_max_rounds, validate_nonempty_entries,
};
use crate::custom_rule::{RawCustomRule, parse_custom_rules};
use crate::types::{Lang, RepoConfig, StopGateMode};

const ALLOWED_KEYS: &str = "languages, max_prod_file_lines, max_prod_file_lines_by_lang, layer_order, crate_order, isolated_layers, gate_timeout_ms, ts_layer_order, ts_tla_specs, exclude_dirs, disabled_rules, wire_dto_types, wire_client_dirs, wire_api_prefixes, wire_codec_globs, rust_features, rust_all_features, rust_no_default_features, custom_rules, [rust], [go], [ts], [wire], [gate]";

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct RawRepoConfig {
    languages: Vec<String>,
    max_prod_file_lines: Option<usize>,
    max_prod_file_lines_by_lang: BTreeMap<String, usize>,
    layer_order: Vec<String>,
    crate_order: Vec<String>,
    isolated_layers: Option<Vec<String>>,
    gate_timeout_ms: Option<u64>,
    ts_layer_order: Vec<String>,
    ts_tla_specs: Vec<String>,
    exclude_dirs: Vec<String>,
    disabled_rules: Vec<String>,
    wire_dto_types: Vec<String>,
    wire_client_dirs: Vec<String>,
    wire_api_prefixes: Option<Vec<String>>,
    wire_codec_globs: Option<Vec<String>>,
    rust_features: Vec<String>,
    rust_all_features: bool,
    rust_no_default_features: bool,
    rust: RawRustSection,
    go: RawGoSection,
    #[serde(alias = "typescript")]
    ts: RawTsSection,
    wire: RawWireSection,
    gate: RawGateSection,
    custom_rules: Vec<RawCustomRule>,
}

/// Loads `<root>/deslop.toml` if present, falling back to `RepoConfig::default()` if absent.
///
/// # Errors
/// Returns a self-explanatory message if `deslop.toml` exists but contains invalid syntax or unknown fields.
pub fn load_repo_config(root: &Path) -> Result<RepoConfig, String> {
    let path = root.join("deslop.toml");
    if !path.is_file() {
        return Ok(RepoConfig::default());
    }
    let content = fs::read_to_string(&path).map_err(|err| {
        format!(
            "Could not read '{}': {err}. Fix file permissions or check the path.",
            path.display()
        )
    })?;
    parse_repo_config(&content)
}

/// Parses `deslop.toml` source text into `RepoConfig`.
///
/// # Errors
/// Reports the syntax or field error alongside the allowed configuration keys.
pub(crate) fn parse_repo_config(raw: &str) -> Result<RepoConfig, String> {
    let parsed: RawRepoConfig = toml::from_str(raw)
        .map_err(|err| format!("Invalid deslop.toml: {err}. Allowed keys: {ALLOWED_KEYS}."))?;

    let mut cfg = RepoConfig::default();
    cfg.languages = parse_languages(&parsed.languages)?;
    cfg.max_prod_file_lines =
        validate_max_lines(parsed.max_prod_file_lines, cfg.max_prod_file_lines)?;
    cfg.max_prod_file_lines_by_lang = parse_max_lines_by_lang(&parsed.max_prod_file_lines_by_lang)?;
    cfg.layer_order = parsed.layer_order;
    cfg.crate_order = parsed.crate_order;
    if let Some(layers) = parsed.isolated_layers {
        cfg.isolated_layers = validate_nonempty_entries(layers, "isolated_layers")?;
    }
    cfg.gate_timeout_ms = resolve_gate_timeout_ms(
        parsed.gate_timeout_ms,
        parsed.gate.step_timeout_ms,
        cfg.gate_timeout_ms,
    )?;
    if parsed.gate.stop_gate == Some(true) {
        cfg.stop_gate = StopGateMode::Enabled;
    }
    cfg.stop_gate_max_rounds =
        resolve_stop_gate_max_rounds(parsed.gate.stop_gate_max_rounds, cfg.stop_gate_max_rounds)?;
    cfg.exclude_dirs = parsed.exclude_dirs;
    cfg.disabled_rules = parsed.disabled_rules;

    cfg.rust_feature_selection = merge_rust_features(
        RawRustSection {
            features: parsed.rust_features,
            all_features: parsed.rust_all_features,
            no_default_features: parsed.rust_no_default_features,
        },
        parsed.rust,
    )?;

    cfg.go_ui_post_funcs = resolve_optional_nonempty_list(
        None,
        parsed.go.ui_post_funcs,
        cfg.go_ui_post_funcs,
        "[go].ui_post_funcs",
    )?;
    cfg.go_ui_render_returns = resolve_optional_nonempty_list(
        None,
        parsed.go.ui_render_returns,
        cfg.go_ui_render_returns,
        "[go].ui_render_returns",
    )?;

    cfg.ts_layer_order = merge_unique_strings(parsed.ts_layer_order, parsed.ts.layer_order);
    cfg.ts_tla_specs = merge_unique_strings(parsed.ts_tla_specs, parsed.ts.tla_specs);

    cfg.wire_dto_types = merge_unique_strings(parsed.wire_dto_types, parsed.wire.dto_types);
    cfg.wire_client_dirs = merge_unique_strings(parsed.wire_client_dirs, parsed.wire.client_dirs);
    cfg.wire_api_prefixes = resolve_optional_nonempty_list(
        parsed.wire_api_prefixes,
        parsed.wire.api_prefixes,
        cfg.wire_api_prefixes,
        "[wire].api_prefixes",
    )?;
    cfg.wire_codec_globs = resolve_optional_nonempty_list(
        parsed.wire_codec_globs,
        parsed.wire.codec_globs,
        cfg.wire_codec_globs,
        "[wire].codec_globs",
    )?;
    cfg.wire_backend_event_prefixes = resolve_optional_nonempty_list(
        None,
        parsed.wire.backend_event_prefixes,
        cfg.wire_backend_event_prefixes,
        "[wire].backend_event_prefixes",
    )?;
    cfg.wire_frontend_event_prefixes = resolve_optional_nonempty_list(
        None,
        parsed.wire.frontend_event_prefixes,
        cfg.wire_frontend_event_prefixes,
        "[wire].frontend_event_prefixes",
    )?;

    cfg.custom_rules = parse_custom_rules(parsed.custom_rules)?;
    Ok(cfg)
}

fn parse_languages(items: &[String]) -> Result<Vec<Lang>, String> {
    let mut out = Vec::new();
    for item in items {
        let lang = Lang::parse(item).ok_or_else(|| {
            format!(
                "Invalid deslop.toml: unknown language '{item}'. Supported values are rust, go, typescript."
            )
        })?;
        if !out.contains(&lang) {
            out.push(lang);
        }
    }
    Ok(out)
}

fn validate_max_lines(explicit: Option<usize>, default_val: usize) -> Result<usize, String> {
    let Some(limit) = explicit else {
        return Ok(default_val);
    };
    if limit == 0 {
        return Err("Invalid deslop.toml: `max_prod_file_lines` must be at least 1.".to_string());
    }
    Ok(limit)
}

fn parse_max_lines_by_lang(raw: &BTreeMap<String, usize>) -> Result<BTreeMap<Lang, usize>, String> {
    let mut out = BTreeMap::new();
    for (lang_key, &limit) in raw {
        let lang = Lang::parse(lang_key).ok_or_else(|| {
            format!(
                "Invalid deslop.toml: unknown language '{lang_key}' in `max_prod_file_lines_by_lang`. Supported values are rust, go, typescript."
            )
        })?;
        if limit == 0 {
            return Err(format!(
                "Invalid deslop.toml: `max_prod_file_lines_by_lang.{lang_key}` must be at least 1."
            ));
        }
        out.insert(lang, limit);
    }
    Ok(out)
}

#[cfg(test)]
mod tests;
