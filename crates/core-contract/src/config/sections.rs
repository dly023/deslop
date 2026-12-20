//! Structured domain sub-table definitions and merge helpers for `deslop.toml`.

use serde::Deserialize;

use crate::types::{DefaultFeaturesMode, RustFeatureSelection};

/// `[rust]` sub-table in `deslop.toml`.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub(crate) struct RawRustSection {
    pub(crate) features: Vec<String>,
    pub(crate) all_features: bool,
    pub(crate) no_default_features: bool,
}

/// `[go]` sub-table in `deslop.toml`.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub(crate) struct RawGoSection {
    pub(crate) ui_post_funcs: Option<Vec<String>>,
    pub(crate) ui_render_returns: Option<Vec<String>>,
}

/// `[ts]` (or `[typescript]`) sub-table in `deslop.toml`.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub(crate) struct RawTsSection {
    pub(crate) layer_order: Vec<String>,
    pub(crate) tla_specs: Vec<String>,
}

/// `[wire]` sub-table in `deslop.toml`.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub(crate) struct RawWireSection {
    pub(crate) dto_types: Vec<String>,
    pub(crate) client_dirs: Vec<String>,
    pub(crate) api_prefixes: Option<Vec<String>>,
    pub(crate) codec_globs: Option<Vec<String>>,
    pub(crate) backend_event_prefixes: Option<Vec<String>>,
    pub(crate) frontend_event_prefixes: Option<Vec<String>>,
}

/// `[gate]` sub-table in `deslop.toml`.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub(crate) struct RawGateSection {
    pub(crate) step_timeout_ms: Option<u64>,
    pub(crate) stop_gate: Option<bool>,
    pub(crate) stop_gate_max_rounds: Option<u32>,
}

/// Validates `[gate].stop_gate_max_rounds` within `1..=32`.
pub(crate) fn resolve_stop_gate_max_rounds(
    explicit: Option<u32>,
    default_rounds: u32,
) -> Result<u32, String> {
    let Some(rounds) = explicit else {
        return Ok(default_rounds);
    };
    if !(1..=32).contains(&rounds) {
        return Err(
            "Invalid deslop.toml: `[gate].stop_gate_max_rounds` must be between 1 and 32."
                .to_string(),
        );
    }
    Ok(rounds)
}

/// Merges legacy flat `rust_*` keys with the `[rust]` section and rejects contradictions.
pub(crate) fn merge_rust_features(
    flat: RawRustSection,
    section: RawRustSection,
) -> Result<RustFeatureSelection, String> {
    let all_features = flat.all_features || section.all_features;
    let no_default_features = flat.no_default_features || section.no_default_features;
    let features = merge_unique_strings(flat.features, section.features);
    if all_features && (!features.is_empty() || no_default_features) {
        return Err(
            "Invalid deslop.toml: `rust_all_features` / `[rust].all_features` cannot be combined with `features` or `no_default_features`."
                .to_string(),
        );
    }
    if all_features {
        Ok(RustFeatureSelection::AllFeatures)
    } else if no_default_features || !features.is_empty() {
        let default_features = if no_default_features {
            DefaultFeaturesMode::DisableDefault
        } else {
            DefaultFeaturesMode::IncludeDefault
        };
        Ok(RustFeatureSelection::Selected {
            default_features,
            features,
        })
    } else {
        Ok(RustFeatureSelection::Default)
    }
}

/// Merges flat `gate_timeout_ms` with `[gate].step_timeout_ms` and enforces `>= 1000` ms.
pub(crate) fn resolve_gate_timeout_ms(
    flat: Option<u64>,
    section: Option<u64>,
    default_ms: u64,
) -> Result<u64, String> {
    let resolved = match (flat, section) {
        (Some(a), Some(b)) if a != b => {
            return Err(format!(
                "Invalid deslop.toml: conflicting `gate_timeout_ms` ({a}) and `[gate].step_timeout_ms` ({b}). Set only one or make them match."
            ));
        }
        (Some(a), _) => a,
        (None, Some(b)) => b,
        (None, None) => default_ms,
    };
    if resolved < 1_000 {
        return Err(
            "Invalid deslop.toml: `gate_timeout_ms` / `[gate].step_timeout_ms` must be at least 1000 ms."
                .to_string(),
        );
    }
    Ok(resolved)
}

/// Merges two string lists preserving first-seen order without duplicates.
pub(crate) fn merge_unique_strings(primary: Vec<String>, secondary: Vec<String>) -> Vec<String> {
    let mut out = Vec::with_capacity(primary.len().saturating_add(secondary.len()));
    for item in primary.into_iter().chain(secondary) {
        if !out.contains(&item) {
            out.push(item);
        }
    }
    out
}

/// Resolves an optional override list, merging flat and sub-table overrides when present.
pub(crate) fn resolve_optional_nonempty_list(
    flat: Option<Vec<String>>,
    section: Option<Vec<String>>,
    default_val: Vec<String>,
    field_label: &str,
) -> Result<Vec<String>, String> {
    let combined = match (flat, section) {
        (None, None) => return Ok(default_val),
        (Some(a), None) => a,
        (None, Some(b)) => b,
        (Some(a), Some(b)) => merge_unique_strings(a, b),
    };
    if combined.iter().any(|item| item.trim().is_empty()) {
        return Err(format!(
            "Invalid deslop.toml: `{field_label}` entries must not be empty."
        ));
    }
    Ok(combined)
}

/// Validates an optional list of non-empty identifiers (allowing empty list to disable a feature).
pub(crate) fn validate_nonempty_entries(
    items: Vec<String>,
    field_label: &str,
) -> Result<Vec<String>, String> {
    if items.iter().any(|item| item.trim().is_empty()) {
        return Err(format!(
            "Invalid deslop.toml: `{field_label}` entries must not be empty."
        ));
    }
    Ok(items)
}
