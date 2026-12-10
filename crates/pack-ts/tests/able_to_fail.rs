//! "Able to fail" verification proof for all 9 TypeScript static D0 rules.

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use core_contract::types::{Finding, RepoConfig};
use core_runner::pack::{LanguagePack, ScanContext};
use core_scanner::walker::discover_files;
use pack_ts::TypeScriptPack;
use pack_ts::rules_catalog::TS_RULES;

static TS_SEQ: AtomicU64 = AtomicU64::new(0);

struct TsRuleCase {
    rule_id: &'static str,
    rel_file: &'static str,
    bad_src: &'static str,
    good_src: &'static str,
}

fn scan_ts_fixture(files: &[(&str, &str)]) -> Result<Vec<Finding>, String> {
    let seq = TS_SEQ.fetch_add(1, Ordering::Relaxed);
    let root: PathBuf =
        std::env::temp_dir().join(format!("deslop-ts-atf-{}-{seq}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    for (rel, body) in files {
        let full = root.join(rel);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        fs::write(&full, body).map_err(|e| e.to_string())?;
    }
    let cfg = RepoConfig::default();
    let discovered = discover_files(&root, &cfg);
    let pack = TypeScriptPack;
    let ctx = ScanContext {
        root: &root,
        files: &discovered,
        config: &cfg,
    };
    let findings = pack.scan_static(&ctx).findings;
    let _ = fs::remove_dir_all(&root);
    Ok(findings)
}

#[test]
fn all_9_ts_rules_prove_able_to_fail_and_pass_clean() {
    let cases: &[TsRuleCase] = &[
        TsRuleCase {
            rule_id: "TS_EXPLICIT_ANY",
            rel_file: "src/app.ts",
            bad_src: "export function parse(raw: any): string { return String(raw); }\n",
            good_src: "export function parse(raw: unknown): string { return String(raw); }\n",
        },
        TsRuleCase {
            rule_id: "TS_SUPPRESSION_NO_REASON",
            rel_file: "src/app.ts",
            bad_src: "// @ts-ignore\nconst n: number = 'x';\n",
            good_src: "// @ts-expect-error -- Upstream SDK types omit internal session header\nconst n = 1;\n",
        },
        TsRuleCase {
            rule_id: "TS_EMPTY_CATCH",
            rel_file: "src/app.ts",
            bad_src: "try { work(); } catch (err) {}\n",
            good_src: "try { work(); } catch (err) { handleError(err); }\n",
        },
        TsRuleCase {
            rule_id: "TS_HARDCODED_FALLBACK_SECRET",
            rel_file: "src/config.ts",
            bad_src: "export const JWT_SECRET = process.env.JWT_SECRET || \"dev-fallback\";\n",
            good_src: "export const OPTIONAL_PW = process.env.ETA_E2E_PASSWORD ?? \"\";\nexport function requireSecret(): string { const v = process.env.JWT_SECRET; if (!v) throw new Error(\"JWT_SECRET env var is required\"); return v; }\n",
        },
        TsRuleCase {
            rule_id: "TS_CONSOLE_IN_PROD",
            rel_file: "src/app.ts",
            bad_src: "export function run() { console.log(\"debug\"); }\n",
            good_src: "export function run(log: (m: string) => void) { log(\"started\"); }\n",
        },
        TsRuleCase {
            rule_id: "TS_JSON_DEEP_CLONE",
            rel_file: "src/state.ts",
            bad_src: "export function copyState<T>(s: T): T { return JSON.parse(JSON.stringify(s)); }\n",
            good_src: "export function copyState<T>(s: T): T { return structuredClone(s); }\n",
        },
        TsRuleCase {
            rule_id: "TS_SORT_NO_COMPARATOR",
            rel_file: "src/list.ts",
            bad_src: "export function top(nums: number[]) { return nums.sort(); }\n",
            good_src: "export function top(nums: number[]) { return nums.toSorted((a, b) => a - b); }\n",
        },
        TsRuleCase {
            rule_id: "TS_ASYNC_NO_AWAIT",
            rel_file: "src/api.ts",
            bad_src: "export async function version() {\n  return \"1.0.0\";\n}\n",
            good_src: "export async function version() {\n  return await fetchVersion();\n}\n",
        },
        TsRuleCase {
            rule_id: "TS_VOIDED_PROMISE",
            rel_file: "src/api.ts",
            bad_src: "export function trigger() { void syncState(); }\n",
            good_src: "export function trigger() {\n  void syncState()\n    .then(onDone)\n    .catch(reportError);\n}\n",
        },
    ];

    let tested_ids: BTreeSet<&str> = cases.iter().map(|c| c.rule_id).collect();
    let catalog_ids: BTreeSet<&str> = TS_RULES.iter().map(|r| r.id).collect();
    assert_eq!(tested_ids, catalog_ids);

    for case in cases {
        let bad = scan_ts_fixture(&[(case.rel_file, case.bad_src)]).unwrap();
        assert!(
            bad.iter().any(|f| f.rule_id == case.rule_id),
            "Rule {} failed on broken TS fixture:\n{}",
            case.rule_id,
            case.bad_src
        );

        let good = scan_ts_fixture(&[(case.rel_file, case.good_src)]).unwrap();
        assert!(
            !good.iter().any(|f| f.rule_id == case.rule_id),
            "Rule {} false-fired on clean TS fixture:\n{}\nFindings: {:?}",
            case.rule_id,
            case.good_src,
            good
        );
    }
}
