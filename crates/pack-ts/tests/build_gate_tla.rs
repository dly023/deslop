//! Target-triggered `tla-ts` D2 gate step, discovery, monorepo, provenance, and doctor probe tests.

use std::fs;
use std::sync::atomic::{AtomicU64, Ordering};

use core_contract::types::{Layer, Phase, RepoConfig, Status};
use core_runner::pack::{FailFastMode, GateContext, LanguagePack, ProbeLevel};
use pack_ts::TypeScriptPack;
use pack_ts::tla::{
    TargetLayout, discover_tla_specs, partition_configured_tla_specs, repo_has_tla_specs,
};

static TLA_TEST_SEQ: AtomicU64 = AtomicU64::new(0);

fn d1_skips() -> Vec<String> {
    ["ts_typecheck", "ts_lint", "ts_knip"]
        .into_iter()
        .map(str::to_string)
        .collect()
}

fn fresh_temp_dir(label: &str) -> std::path::PathBuf {
    let id = TLA_TEST_SEQ.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("deslop-tla-{label}-{}-{id}", std::process::id()))
}

#[cfg(unix)]
fn write_mock_tla(dir: &std::path::Path, script_body: &str) {
    use std::os::unix::fs::PermissionsExt;
    let bin_dir = dir.join("node_modules/.bin");
    let _ = fs::create_dir_all(&bin_dir);
    let bin_path = bin_dir.join("tla");
    let _ = fs::write(&bin_path, script_body);
    let _ = fs::set_permissions(&bin_path, fs::Permissions::from_mode(0o755));
}

#[test]
fn discovers_all_tla_ts_suffixes_honors_exclude_dirs_and_ignores_vendor_and_bare_tla() {
    let dir = fresh_temp_dir("discover");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::create_dir_all(dir.join("specs")).unwrap();
    fs::create_dir_all(dir.join("fixtures")).unwrap();
    fs::create_dir_all(dir.join("node_modules/pkg")).unwrap();
    fs::create_dir_all(dir.join("dist")).unwrap();

    fs::write(dir.join("package.json"), "{\"name\":\"demo\"}\n").unwrap();
    fs::write(
        dir.join("node_modules/pkg/ignored.tla.ts"),
        "export const inv = () => true;\n",
    )
    .unwrap();
    fs::write(
        dir.join("dist/ignored.tla.ts"),
        "export const inv = () => true;\n",
    )
    .unwrap();
    fs::write(
        dir.join("fixtures/excluded.tla.ts"),
        "export const inv = () => true;\n",
    )
    .unwrap();
    fs::write(
        dir.join("specs/Helper.tla"),
        "---- MODULE Helper ----\n====\n",
    )
    .unwrap();

    let cfg_excluded = RepoConfig {
        exclude_dirs: vec!["fixtures".to_string()],
        ..RepoConfig::default()
    };
    assert!(
        discover_tla_specs(&dir, &dir, "", &cfg_excluded, TargetLayout::SingleTarget).is_empty()
    );
    assert!(
        discover_tla_specs(
            &dir,
            &dir,
            "",
            &RepoConfig::default(),
            TargetLayout::SingleTarget
        ) == vec!["fixtures/excluded.tla.ts".to_string()]
    );

    fs::write(dir.join("deslop.toml"), "exclude_dirs = [\"fixtures\"]\n").unwrap();
    assert!(!repo_has_tla_specs(&dir));

    fs::write(
        dir.join("src/counter.tla.ts"),
        "let n = 0;\nexport const inc = () => { n += 1; };\nexport const ok = () => n < 3;\n",
    )
    .unwrap();
    fs::write(
        dir.join("src/alt.tla.mts"),
        "export const ok = () => true;\n",
    )
    .unwrap();
    fs::write(
        dir.join("src/legacy.tla.js"),
        "export const ok = () => true;\n",
    )
    .unwrap();
    fs::write(dir.join("specs/Lock.tla"), "---- MODULE Lock ----\n====\n").unwrap();
    fs::write(dir.join("specs/Lock.cfg"), "SPECIFICATION Spec\n").unwrap();
    fs::write(dir.join("src/state.ts"), "export const x = 1;\n").unwrap();

    let cfg_with_specs = RepoConfig {
        exclude_dirs: vec!["fixtures".to_string()],
        ts_tla_specs: vec!["./src/state.ts".to_string(), "src/missing.ts".to_string()],
        ..RepoConfig::default()
    };
    assert_eq!(
        discover_tla_specs(&dir, &dir, "", &cfg_with_specs, TargetLayout::SingleTarget),
        vec![
            "specs/Lock.tla".to_string(),
            "src/alt.tla.mts".to_string(),
            "src/counter.tla.ts".to_string(),
            "src/legacy.tla.js".to_string(),
            "src/state.ts".to_string(),
        ]
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn triggers_only_on_pre_pr_and_fails_loudly_on_missing_or_traversal_specs() {
    let dir = fresh_temp_dir("phase");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(dir.join("package.json"), "{\"name\":\"demo\"}\n").unwrap();
    fs::write(dir.join("src/app.ts"), "export const ok = true;\n").unwrap();

    let cfg = RepoConfig::default();
    let skips = d1_skips();
    let empty_pre_pr = GateContext {
        root: &dir,
        phase: Phase::PrePr,
        skip_steps: &skips,
        fail_fast: FailFastMode::RunAll,
        config: &cfg,
        snapshot: None,
    };
    assert!(TypeScriptPack.run_build_steps(&empty_pre_pr).is_empty());

    fs::write(
        dir.join("src/counter.tla.ts"),
        "export const ok = () => true;\n",
    )
    .unwrap();

    let post_build_ctx = GateContext {
        root: &dir,
        phase: Phase::PostBuild,
        skip_steps: &skips,
        fail_fast: FailFastMode::RunAll,
        config: &cfg,
        snapshot: None,
    };
    assert!(TypeScriptPack.run_build_steps(&post_build_ctx).is_empty());

    let pre_pr_ctx = GateContext {
        root: &dir,
        phase: Phase::PrePr,
        skip_steps: &skips,
        fail_fast: FailFastMode::RunAll,
        config: &cfg,
        snapshot: None,
    };
    let steps = TypeScriptPack.run_build_steps(&pre_pr_ctx);
    assert_eq!(steps.len(), 1);
    assert_eq!(steps[0].name, "ts_tla");
    assert_eq!(steps[0].layer, Layer::RuntimeD2);
    assert!(matches!(
        steps[0].status,
        Status::Degraded | Status::Pass | Status::Fail
    ));

    let bad_cfg = RepoConfig {
        ts_tla_specs: vec!["src/typo.ts".to_string(), "../escape.ts".to_string()],
        ..RepoConfig::default()
    };
    let bad_ctx = GateContext {
        root: &dir,
        phase: Phase::PrePr,
        skip_steps: &skips,
        fail_fast: FailFastMode::StopOnFailure,
        config: &bad_cfg,
        snapshot: None,
    };
    let bad_steps = TypeScriptPack.run_build_steps(&bad_ctx);
    let miss = bad_steps.last().unwrap();
    assert_eq!(miss.name, "ts_tla");
    assert_eq!(miss.layer, Layer::RuntimeD2);
    assert_eq!(miss.status, Status::Fail);
    assert!(miss.details.iter().any(|d| d.contains("src/typo.ts")));
    assert!(miss.details.iter().any(|d| d.contains("../escape.ts")));

    let mut skip_tla = skips;
    skip_tla.push("ts_tla".to_string());
    let skipped_ctx = GateContext {
        root: &dir,
        phase: Phase::PrePr,
        skip_steps: &skip_tla,
        fail_fast: FailFastMode::RunAll,
        config: &bad_cfg,
        snapshot: None,
    };
    assert!(TypeScriptPack.run_build_steps(&skipped_ctx).is_empty());

    let _ = fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn mock_tla_binary_passes_fails_loudly_and_handles_monorepo_doctor_and_provenance() {
    let dir = fresh_temp_dir("monorepo");
    let _ = fs::remove_dir_all(&dir);
    let web = dir.join("web");
    let api = dir.join("api");
    fs::create_dir_all(web.join("src")).unwrap();
    fs::create_dir_all(web.join("fixtures")).unwrap();
    fs::create_dir_all(api.join("src")).unwrap();
    fs::create_dir_all(dir.join("shared")).unwrap();

    fs::write(web.join("package.json"), "{\"name\":\"web\"}\n").unwrap();
    fs::write(api.join("package.json"), "{\"name\":\"api\"}\n").unwrap();
    fs::write(web.join("src/counter.ts"), "export let n = 0;\n").unwrap();
    fs::write(web.join("fixtures/bad.tla.ts"), "export const x = 1;\n").unwrap();
    fs::write(
        dir.join("shared/protocol.tla.ts"),
        "export const ok = () => true;\n",
    )
    .unwrap();
    fs::write(
        dir.join("deslop.toml"),
        "exclude_dirs = [\"web/fixtures\"]\nts_tla_specs = [\"web/src/counter.ts\", \"shared/protocol.tla.ts\"]\n",
    )
    .unwrap();

    // Install mock `tla` ONLY inside `web/node_modules/.bin/tla` and support `-h` fallback only.
    write_mock_tla(
        &web,
        "#!/bin/sh\nif [ \"$1\" = \"tlapm\" ]; then\n  exit 1\nfi\nif [ \"$1\" = \"-h\" ]; then\n  echo \"Usage: tla <Spec.tla|spec.ts>...\"\n  exit 1\nfi\necho \"args:$*\"\nexit 0\n",
    );

    let doctor = TypeScriptPack.doctor_probes(&dir);
    let tla_check = doctor.iter().find(|c| c.name == "tla").unwrap();
    assert_eq!(tla_check.level, ProbeLevel::Healthy);
    assert_eq!(tla_check.observation, "tla-ts CLI");

    let (tools, _locks) = TypeScriptPack.collect_provenance(&dir);
    assert_eq!(tools.get("tla").map(String::as_str), Some("tla-ts CLI"));

    let cfg = core_contract::config::load_repo_config(&dir).unwrap();
    let skips = d1_skips();
    let ctx = GateContext {
        root: &dir,
        phase: Phase::PrePr,
        skip_steps: &skips,
        fail_fast: FailFastMode::RunAll,
        config: &cfg,
        snapshot: None,
    };
    let ok_steps = TypeScriptPack.run_build_steps(&ctx);
    assert_eq!(ok_steps.len(), 2, "steps: {ok_steps:?}");
    assert_eq!(ok_steps[0].name, "ts_tla(web)");
    assert_eq!(ok_steps[0].status, Status::Pass);
    assert_eq!(ok_steps[0].layer, Layer::RuntimeD2);
    assert_eq!(ok_steps[1].name, "ts_tla");
    assert_eq!(ok_steps[1].status, Status::Pass);
    assert_eq!(ok_steps[1].layer, Layer::RuntimeD2);

    let part = partition_configured_tla_specs(
        &dir,
        &[("web".to_string(), web.clone()), ("api".to_string(), api)],
        &cfg.ts_tla_specs,
    );
    assert_eq!(
        part.unowned_root_specs,
        vec!["shared/protocol.tla.ts".to_string()]
    );
    assert!(part.missing_or_invalid.is_empty());

    // Now simulate a failing invariant counterexample via `tlapm --version` probe + exit 1.
    write_mock_tla(
        &web,
        "#!/bin/sh\nif [ \"$1\" = \"tlapm\" ] && [ \"$2\" = \"--version\" ]; then\n  echo \"tla-ts 0.0.22\"\n  exit 0\nfi\necho \"Error: Invariant ok is violated.\"\necho \"State 3: <inc line 2> n = 3\"\nexit 1\n",
    );
    let (tools_v, _) = TypeScriptPack.collect_provenance(&dir);
    assert_eq!(
        tools_v.get("tla").map(String::as_str),
        Some("tla-ts 0.0.22")
    );

    let fail_steps = TypeScriptPack.run_build_steps(&ctx);
    assert!(fail_steps.iter().all(|s| s.status == Status::Fail));
    assert!(
        fail_steps[0]
            .details
            .iter()
            .any(|l| l.contains("Invariant ok is violated")),
        "details: {:?}",
        fail_steps[0].details
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn covers_single_vs_multi_target_fallback_whitespace_specs_and_exclude_sub_rules() {
    let dir = fresh_temp_dir("edge");
    let _ = fs::remove_dir_all(&dir);
    let web = dir.join("web");
    let api = dir.join("api");
    fs::create_dir_all(web.join("src")).unwrap();
    fs::create_dir_all(web.join("fixtures")).unwrap();
    fs::create_dir_all(web.join("vendor_specs")).unwrap();
    fs::create_dir_all(api.join("src")).unwrap();
    fs::write(web.join("package.json"), "{\"name\":\"web\"}\n").unwrap();
    fs::write(web.join("src/counter.ts"), "export let n = 0;\n").unwrap();
    fs::write(web.join("fixtures/a.tla.ts"), "export const a = 1;\n").unwrap();
    fs::write(web.join("vendor_specs/b.tla.ts"), "export const b = 1;\n").unwrap();
    fs::write(dir.join("deslop.toml"), "ts_tla_specs = [\"   \"]\n").unwrap();
    let _ = fs::remove_file(web.join("fixtures/a.tla.ts"));
    let _ = fs::remove_file(web.join("vendor_specs/b.tla.ts"));
    assert!(!repo_has_tla_specs(&dir));

    fs::write(web.join("fixtures/a.tla.ts"), "export const a = 1;\n").unwrap();
    fs::write(web.join("vendor_specs/b.tla.ts"), "export const b = 1;\n").unwrap();

    let cfg = RepoConfig {
        exclude_dirs: vec![
            String::new(),
            "vendor_specs".to_string(),
            "web/fixtures/".to_string(),
            "api/other".to_string(),
        ],
        ts_tla_specs: vec!["src/counter.ts".to_string()],
        ..RepoConfig::default()
    };
    assert_eq!(
        discover_tla_specs(&dir, &web, "web", &cfg, TargetLayout::SingleTarget),
        vec!["src/counter.ts".to_string()]
    );
    assert!(discover_tla_specs(&dir, &web, "web", &cfg, TargetLayout::MultiTarget).is_empty());

    let single_part = partition_configured_tla_specs(
        &dir,
        &[("web".to_string(), web.clone())],
        &cfg.ts_tla_specs,
    );
    assert!(single_part.missing_or_invalid.is_empty());
    assert!(single_part.unowned_root_specs.is_empty());

    fs::write(api.join("package.json"), "{\"name\":\"api\"}\n").unwrap();
    let multi_part = partition_configured_tla_specs(
        &dir,
        &[("web".to_string(), web), ("api".to_string(), api)],
        &cfg.ts_tla_specs,
    );
    assert_eq!(
        multi_part.missing_or_invalid,
        vec!["src/counter.ts".to_string()]
    );

    // Repo with no package.json still detects standalone auto-discovered specs.
    let solo = fresh_temp_dir("solo");
    let _ = fs::remove_dir_all(&solo);
    fs::create_dir_all(solo.join("specs")).unwrap();
    fs::write(solo.join("specs/m.tla.ts"), "export const ok = true;\n").unwrap();
    assert!(repo_has_tla_specs(&solo));
    let _ = fs::remove_dir_all(&solo);

    // Repo with sub-package auto-discovered spec (no ts_tla_specs) is detected by repo_has_tla_specs.
    assert!(repo_has_tla_specs(&dir));
    let _ = fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn resolves_local_subpackage_bin_before_hoisted_root_bin() {
    let dir = fresh_temp_dir("resolve");
    let _ = fs::remove_dir_all(&dir);
    let web = dir.join("web");
    let api = dir.join("api");
    fs::create_dir_all(web.join("src")).unwrap();
    fs::create_dir_all(api.join("src")).unwrap();
    fs::write(web.join("package.json"), "{\"name\":\"web\"}\n").unwrap();
    fs::write(api.join("package.json"), "{\"name\":\"api\"}\n").unwrap();
    fs::write(web.join("src/a.tla.ts"), "export const ok = true;\n").unwrap();
    fs::write(api.join("src/b.tla.ts"), "export const ok = true;\n").unwrap();

    write_mock_tla(
        &dir,
        "#!/bin/sh\nif [ \"$1\" = \"tlapm\" ]; then echo \"root-tla\"; exit 0; fi\necho \"from-root:$*\"\nexit 0\n",
    );
    write_mock_tla(
        &web,
        "#!/bin/sh\nif [ \"$1\" = \"tlapm\" ]; then echo \"web-tla\"; exit 0; fi\necho \"from-web:$*\"\nexit 1\n",
    );

    let cfg = RepoConfig::default();
    let skips = d1_skips();
    let ctx = GateContext {
        root: &dir,
        phase: Phase::PrePr,
        skip_steps: &skips,
        fail_fast: FailFastMode::RunAll,
        config: &cfg,
        snapshot: None,
    };
    let steps = TypeScriptPack.run_build_steps(&ctx);
    assert_eq!(steps.len(), 2);
    let api_step = steps.iter().find(|s| s.name == "ts_tla(api)").unwrap();
    let web_step = steps.iter().find(|s| s.name == "ts_tla(web)").unwrap();
    assert_eq!(api_step.status, Status::Pass);
    assert_eq!(web_step.status, Status::Fail);
    assert!(web_step.details.iter().any(|l| l.contains("from-web:")));

    let (tools, _) = TypeScriptPack.collect_provenance(&dir);
    assert_eq!(tools.get("tla").map(String::as_str), Some("root-tla"));
    let _ = fs::remove_dir_all(&dir);
}
