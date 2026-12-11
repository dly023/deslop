//! Parser for repository-level `deslop.toml` settings backed by `toml` + `serde`.

use std::fs;
use std::path::Path;

use serde::Deserialize;

use crate::types::{DefaultFeaturesMode, Lang, RepoConfig, RustFeatureSelection};

const ALLOWED_KEYS: &str = "languages, max_prod_file_lines, layer_order, crate_order, exclude_dirs, disabled_rules, wire_dto_types, wire_client_dirs, rust_features, rust_all_features, rust_no_default_features";

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct RawRepoConfig {
    languages: Vec<String>,
    max_prod_file_lines: Option<usize>,
    layer_order: Vec<String>,
    crate_order: Vec<String>,
    exclude_dirs: Vec<String>,
    disabled_rules: Vec<String>,
    wire_dto_types: Vec<String>,
    wire_client_dirs: Vec<String>,
    rust_features: Vec<String>,
    rust_all_features: bool,
    rust_no_default_features: bool,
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
    let mut parsed: RawRepoConfig = toml::from_str(raw)
        .map_err(|err| format!("Invalid deslop.toml: {err}. Allowed keys: {ALLOWED_KEYS}."))?;

    let mut cfg = RepoConfig::default();
    cfg.languages = parse_languages(&parsed.languages)?;
    cfg.max_prod_file_lines =
        validate_max_lines(parsed.max_prod_file_lines, cfg.max_prod_file_lines)?;
    cfg.layer_order = std::mem::take(&mut parsed.layer_order);
    cfg.crate_order = std::mem::take(&mut parsed.crate_order);
    cfg.exclude_dirs = std::mem::take(&mut parsed.exclude_dirs);
    cfg.disabled_rules = std::mem::take(&mut parsed.disabled_rules);
    cfg.wire_dto_types = std::mem::take(&mut parsed.wire_dto_types);
    cfg.wire_client_dirs = std::mem::take(&mut parsed.wire_client_dirs);
    cfg.rust_feature_selection = build_feature_selection(&mut parsed)?;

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

fn build_feature_selection(parsed: &mut RawRepoConfig) -> Result<RustFeatureSelection, String> {
    let all_features = parsed.rust_all_features;
    let no_default_features = parsed.rust_no_default_features;
    let features = std::mem::take(&mut parsed.rust_features);
    if all_features && (!features.is_empty() || no_default_features) {
        return Err(
            "Invalid deslop.toml: `rust_all_features = true` cannot be combined with `rust_features` or `rust_no_default_features = true`."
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_full_deslop_toml() {
        let cfg = parse_repo_config(
            r#"
languages = ["rust", "go"]
max_prod_file_lines = 500 # keep files concise
layer_order = [
  "core",
  "pack",
  "cli",
]
exclude_dirs = ["fixtures"]
disabled_rules = []
"#,
        )
        .unwrap();
        assert_eq!(cfg.languages, vec![Lang::Rust, Lang::Go]);
        assert_eq!(cfg.max_prod_file_lines, 500);
        assert_eq!(cfg.layer_order, vec!["core", "pack", "cli"]);
        assert_eq!(cfg.exclude_dirs, vec!["fixtures"]);
    }

    #[test]
    fn rejects_unknown_key_with_helpful_hint() {
        let err = parse_repo_config("bogus = 1").unwrap_err();
        assert!(err.contains("Allowed keys"), "got: {err}");
    }

    #[test]
    fn parses_rust_feature_settings_and_rejects_contradictions() {
        let ok = parse_repo_config(
            "rust_no_default_features = true\nrust_features = [\"serde\", \"tokio\"]\n",
        )
        .unwrap();
        assert_eq!(
            ok.rust_feature_selection,
            RustFeatureSelection::Selected {
                default_features: DefaultFeaturesMode::DisableDefault,
                features: vec!["serde".to_string(), "tokio".to_string()],
            }
        );

        let no_def_only = parse_repo_config("rust_no_default_features = true\n").unwrap();
        assert_eq!(
            no_def_only.rust_feature_selection,
            RustFeatureSelection::Selected {
                default_features: DefaultFeaturesMode::DisableDefault,
                features: Vec::new(),
            }
        );

        let feat_only = parse_repo_config("rust_features = [\"alloc\"]\n").unwrap();
        assert_eq!(
            feat_only.rust_feature_selection,
            RustFeatureSelection::Selected {
                default_features: DefaultFeaturesMode::IncludeDefault,
                features: vec!["alloc".to_string()],
            }
        );

        let all = parse_repo_config("rust_all_features = true\n").unwrap();
        assert_eq!(
            all.rust_feature_selection,
            RustFeatureSelection::AllFeatures
        );

        let bad = parse_repo_config("rust_all_features = true\nrust_features = [\"serde\"]\n")
            .unwrap_err();
        assert!(bad.contains("cannot be combined"), "got: {bad}");
    }

    #[test]
    fn load_repo_config_defaults_when_missing_and_reads_present_file() {
        let dir = std::env::temp_dir().join(format!("deslop-cfg-load-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let absent = load_repo_config(&dir).unwrap();
        assert_eq!(
            absent.max_prod_file_lines,
            RepoConfig::default().max_prod_file_lines
        );

        fs::write(dir.join("deslop.toml"), "max_prod_file_lines = 123\n").unwrap();
        let present = load_repo_config(&dir).unwrap();
        assert_eq!(present.max_prod_file_lines, 123);

        let _ = fs::remove_dir_all(&dir);
    }
}
