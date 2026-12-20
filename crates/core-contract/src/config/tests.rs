//! Unit tests for `deslop.toml` flat keys, structured domain sub-tables, and validation rules.

use super::{load_repo_config, parse_repo_config};
use crate::types::{DefaultFeaturesMode, Lang, RepoConfig, RustFeatureSelection};
use std::fs;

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
ts_layer_order = ["domain", "app", "ui"]
ts_tla_specs = ["src/counter.ts"]
exclude_dirs = ["fixtures"]
disabled_rules = []
"#,
    )
    .unwrap();
    assert_eq!(cfg.languages, vec![Lang::Rust, Lang::Go]);
    assert_eq!(cfg.max_prod_file_lines, 500);
    assert_eq!(cfg.layer_order, vec!["core", "pack", "cli"]);
    assert_eq!(cfg.ts_layer_order, vec!["domain", "app", "ui"]);
    assert_eq!(cfg.ts_tla_specs, vec!["src/counter.ts"]);
    assert_eq!(cfg.exclude_dirs, vec!["fixtures"]);
    assert_eq!(cfg.isolated_layers, vec!["pack"]);
    assert_eq!(cfg.gate_timeout_ms, 180_000);

    let poly =
        parse_repo_config("max_prod_file_lines = 800\n[max_prod_file_lines_by_lang]\ngo = 450\n")
            .unwrap();
    assert_eq!(poly.max_lines_for(Lang::Rust), 800);
    assert_eq!(poly.max_lines_for(Lang::Go), 450);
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

    let bad =
        parse_repo_config("rust_all_features = true\nrust_features = [\"serde\"]\n").unwrap_err();
    assert!(bad.contains("cannot be combined"), "got: {bad}");
}

#[test]
fn parses_structured_domain_subtables_and_isolated_layers() {
    let cfg = parse_repo_config(
        r#"
isolated_layers = ["adapter", "plugin"]

[rust]
no_default_features = true
features = ["alloc", "serde"]

[go]
ui_post_funcs = ["PostUI", "Dispatch"]
ui_render_returns = ["ui.Node", "app.View"]

[ts]
layer_order = ["domain", "app", "ui"]
tla_specs = ["models/lock.tla.ts"]

[wire]
dto_types = ["Envelope"]
client_dirs = ["src/rpc"]
api_prefixes = ["/rpc/", "/v2/"]
codec_globs = ["src/wire/**"]
backend_event_prefixes = ["publish(\""]
frontend_event_prefixes = ["listen(\""]

[gate]
step_timeout_ms = 60000
"#,
    )
    .unwrap();

    assert_eq!(cfg.isolated_layers, vec!["adapter", "plugin"]);
    assert_eq!(cfg.gate_timeout_ms, 60_000);
    assert_eq!(
        cfg.rust_feature_selection,
        RustFeatureSelection::Selected {
            default_features: DefaultFeaturesMode::DisableDefault,
            features: vec!["alloc".to_string(), "serde".to_string()],
        }
    );
    assert_eq!(cfg.go_ui_post_funcs, vec!["PostUI", "Dispatch"]);
    assert_eq!(cfg.go_ui_render_returns, vec!["ui.Node", "app.View"]);
    assert_eq!(cfg.ts_layer_order, vec!["domain", "app", "ui"]);
    assert_eq!(cfg.ts_tla_specs, vec!["models/lock.tla.ts"]);
    assert_eq!(cfg.wire_dto_types, vec!["Envelope"]);
    assert_eq!(cfg.wire_client_dirs, vec!["src/rpc"]);
    assert_eq!(cfg.wire_api_prefixes, vec!["/rpc/", "/v2/"]);
    assert_eq!(cfg.wire_codec_globs, vec!["src/wire/**"]);
    assert_eq!(cfg.wire_backend_event_prefixes, vec!["publish(\""]);
    assert_eq!(cfg.wire_frontend_event_prefixes, vec!["listen(\""]);

    let empty_iso = parse_repo_config("isolated_layers = []\n").unwrap();
    assert!(empty_iso.isolated_layers.is_empty());

    let ts_alias = parse_repo_config("[typescript]\nlayer_order = [\"core\", \"ui\"]\n").unwrap();
    assert_eq!(ts_alias.ts_layer_order, vec!["core", "ui"]);

    let bad_timeout = parse_repo_config("[gate]\nstep_timeout_ms = 500\n").unwrap_err();
    assert!(bad_timeout.contains("1000"), "got: {bad_timeout}");

    let conflict_timeout =
        parse_repo_config("gate_timeout_ms = 2000\n[gate]\nstep_timeout_ms = 5000\n").unwrap_err();
    assert!(
        conflict_timeout.contains("conflicting"),
        "got: {conflict_timeout}"
    );

    let matching_timeout =
        parse_repo_config("gate_timeout_ms = 5000\n[gate]\nstep_timeout_ms = 5000\n").unwrap();
    assert_eq!(matching_timeout.gate_timeout_ms, 5_000);

    let boundary_timeout = parse_repo_config("[gate]\nstep_timeout_ms = 1000\n").unwrap();
    assert_eq!(boundary_timeout.gate_timeout_ms, 1_000);

    let sg_enabled =
        parse_repo_config("[gate]\nstop_gate = true\nstop_gate_max_rounds = 7\n").unwrap();
    assert_eq!(sg_enabled.stop_gate, crate::types::StopGateMode::Enabled);
    assert_eq!(sg_enabled.stop_gate_max_rounds, 7);

    let sg_min = parse_repo_config("[gate]\nstop_gate_max_rounds = 1\n").unwrap();
    assert_eq!(sg_min.stop_gate_max_rounds, 1);

    let sg_max = parse_repo_config("[gate]\nstop_gate_max_rounds = 32\n").unwrap();
    assert_eq!(sg_max.stop_gate_max_rounds, 32);

    let sg_zero = parse_repo_config("[gate]\nstop_gate_max_rounds = 0\n").unwrap_err();
    assert!(sg_zero.contains("between 1 and 32"), "got: {sg_zero}");

    let sg_high = parse_repo_config("[gate]\nstop_gate_max_rounds = 33\n").unwrap_err();
    assert!(sg_high.contains("between 1 and 32"), "got: {sg_high}");

    let empty_api = parse_repo_config("[wire]\napi_prefixes = [\"\"]\n").unwrap_err();
    assert!(empty_api.contains("must not be empty"), "got: {empty_api}");

    let empty_iso_err = parse_repo_config("isolated_layers = [\"  \"]\n").unwrap_err();
    assert!(
        empty_iso_err.contains("must not be empty"),
        "got: {empty_iso_err}"
    );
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

#[test]
fn parses_custom_rules_and_rejects_short_copy() {
    let cfg = parse_repo_config(
        r#"
[[custom_rules]]
id = "PROJ_NO_RAW_SQL"
lang = "rust"
severity = "error"
forbid = "sql_query("
glob = "src/**"
summary = "Disallows raw dynamic SQL builders outside repository module."
why = "Raw SQL string interpolation risks injection and bypasses prepared query helpers."
fix = "Route queries through typed `db::queries::*` wrappers instead."
"#,
    )
    .unwrap();
    assert_eq!(cfg.custom_rules.len(), 1);
    assert_eq!(cfg.custom_rules[0].id, "PROJ_NO_RAW_SQL");
    assert_eq!(cfg.custom_rules[0].lang, Some(Lang::Rust));

    let bad = parse_repo_config(
        "[[custom_rules]]\nid = \"PROJ_BAD\"\nforbid = \"x\"\nsummary = \"too short\"\nwhy = \"valid technical explanation here\"\nfix = \"valid technical fix here\"\n",
    )
    .unwrap_err();
    assert!(bad.contains("summary"), "got: {bad}");

    let multi = parse_repo_config(
        r#"
[[custom_rules]]
id = "PROJ_OPEN_WORLD"
severity = "error"
forbid_any = ["\"alpha\"", "\"beta\""]
exclude_globs = ["src/seed.rs", "src/vocab/**"]
summary = "Disallows hardcoded identity literals outside seed tables."
why = "Hardcoded persona or host names break open-world extensibility."
fix = "Route behavior through capabilities or live catalog configuration."
"#,
    )
    .unwrap();
    assert_eq!(
        multi.custom_rules[0].forbid_patterns,
        vec!["\"alpha\"", "\"beta\""]
    );
    assert_eq!(
        multi.custom_rules[0].exclude_globs,
        vec!["src/seed.rs", "src/vocab/**"]
    );

    let empty_pat = parse_repo_config(
        "[[custom_rules]]\nid = \"PROJ_EMPTY\"\nforbid_any = [\"\"]\nsummary = \"valid summary text here\"\nwhy = \"valid technical explanation here\"\nfix = \"valid technical fix here\"\n",
    )
    .unwrap_err();
    assert!(empty_pat.contains("forbid_any"), "got: {empty_pat}");
}
