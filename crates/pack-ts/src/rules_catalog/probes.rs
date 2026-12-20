//! Single-source planted broken/clean probes driving both `able_to_fail` and `deslop selftest`.

use core_contract::types::RuleProbe;

/// Able-to-fail probes covering all 11 TypeScript D0 rules.
pub const TS_PROBES: &[RuleProbe] = &[
    RuleProbe {
        rule_id: "TS_EXPLICIT_ANY",
        bad_files: &[(
            "src/app.ts",
            "export function parse(raw: any): string { return String(raw); }\n",
        )],
        good_files: &[(
            "src/app.ts",
            "export function parse(raw: unknown): string { return String(raw); }\n",
        )],
    },
    RuleProbe {
        rule_id: "TS_SUPPRESSION_NO_REASON",
        bad_files: &[("src/app.ts", "// @ts-ignore\nconst n: number = 'x';\n")],
        good_files: &[(
            "src/app.ts",
            "// @ts-expect-error -- Upstream SDK types omit internal session header\nconst n = 1;\n",
        )],
    },
    RuleProbe {
        rule_id: "TS_EMPTY_CATCH",
        bad_files: &[("src/app.ts", "try { work(); } catch (err) {}\n")],
        good_files: &[(
            "src/app.ts",
            "try { work(); } catch (err) { handleError(err); }\n",
        )],
    },
    RuleProbe {
        rule_id: "TS_HARDCODED_FALLBACK_SECRET",
        bad_files: &[(
            "src/config.ts",
            "export const JWT_SECRET = process.env.JWT_SECRET || \"dev-fallback\";\n",
        )],
        good_files: &[(
            "src/config.ts",
            "export const OPTIONAL_PW = process.env.ETA_E2E_PASSWORD ?? \"\";\nexport function requireSecret(): string { const v = process.env.JWT_SECRET; if (!v) throw new Error(\"JWT_SECRET env var is required\"); return v; }\n",
        )],
    },
    RuleProbe {
        rule_id: "TS_CONSOLE_IN_PROD",
        bad_files: &[(
            "src/app.ts",
            "export function run() { console.log(\"debug\"); }\n",
        )],
        good_files: &[(
            "src/app.ts",
            "export function run(log: (m: string) => void) { log(\"started\"); }\n",
        )],
    },
    RuleProbe {
        rule_id: "TS_JSON_DEEP_CLONE",
        bad_files: &[(
            "src/state.ts",
            "export function copyState<T>(s: T): T { return JSON.parse(JSON.stringify(s)); }\n",
        )],
        good_files: &[(
            "src/state.ts",
            "export function copyState<T>(s: T): T { return structuredClone(s); }\n",
        )],
    },
    RuleProbe {
        rule_id: "TS_SORT_NO_COMPARATOR",
        bad_files: &[(
            "src/list.ts",
            "export function top(nums: number[]) { return nums.sort(); }\n",
        )],
        good_files: &[(
            "src/list.ts",
            "export function top(nums: number[]) { return nums.toSorted((a, b) => a - b); }\n",
        )],
    },
    RuleProbe {
        rule_id: "TS_ASYNC_NO_AWAIT",
        bad_files: &[(
            "src/api.ts",
            "export async function version() {\n  return \"1.0.0\";\n}\n",
        )],
        good_files: &[(
            "src/api.ts",
            "export async function version() {\n  return await fetchVersion();\n}\n",
        )],
    },
    RuleProbe {
        rule_id: "TS_VOIDED_PROMISE",
        bad_files: &[(
            "src/api.ts",
            "export function trigger() { void syncState(); }\n",
        )],
        good_files: &[(
            "src/api.ts",
            "export function trigger() {\n  void syncState()\n    .then(onDone)\n    .catch(reportError);\n}\n",
        )],
    },
    RuleProbe {
        rule_id: "TS_TYPE_LAUNDERING",
        bad_files: &[(
            "src/cast.ts",
            "export function decode(raw: string): number { return raw as unknown as number; }\n",
        )],
        good_files: &[(
            "src/cast.ts",
            "// SAFETY: Wire frame version prefix was validated by magic header parser\nexport function decode(raw: string): number { return raw as unknown as number; }\n",
        )],
    },
    RuleProbe {
        rule_id: "TS_ARCH_BOUNDARY",
        bad_files: &[
            ("deslop.toml", "ts_layer_order = [\"domain\", \"ui\"]\n"),
            (
                "src/domain/model.ts",
                "import { Widget } from '../ui/widget';\nexport type Item = Widget;\n",
            ),
            (
                "src/ui/widget.ts",
                "export interface Widget { id: string }\n",
            ),
        ],
        good_files: &[
            ("deslop.toml", "ts_layer_order = [\"domain\", \"ui\"]\n"),
            (
                "src/domain/model.ts",
                "export interface Item { id: string }\n",
            ),
            (
                "src/ui/widget.ts",
                "import type { Item } from '../domain/model';\nexport type Widget = Item;\n",
            ),
        ],
    },
    RuleProbe {
        rule_id: "TS_REDUNDANT_CATCH",
        bad_files: &[(
            "src/load.ts",
            "export function load(raw: string) { try { return JSON.parse(raw); } catch (err) { throw err; } }\n",
        )],
        good_files: &[(
            "src/load.ts",
            "export function load(raw: string) { try { return JSON.parse(raw); } catch (err) { throw new Error('Invalid JSON', { cause: err }); } }\n",
        )],
    },
    RuleProbe {
        rule_id: "TS_DUPLICATE_HELPER",
        bad_files: &[(
            "src/util.ts",
            "function sumAlpha(items: string[]): number {\n  let total = 0;\n  for (const item of items) {\n    const clean = item.trim();\n    if (clean.length > 0) {\n      total += clean.length;\n    }\n  }\n  return total;\n}\nfunction sumBeta(entries: string[]): number {\n  let acc = 0;\n  for (const entry of entries) {\n    const trimmed = entry.trim();\n    if (trimmed.length > 0) {\n      acc += trimmed.length;\n    }\n  }\n  return acc;\n}\n",
        )],
        good_files: &[(
            "src/util.ts",
            "function sumNames(items: Entry[]): number {\n  let total = 0;\n  for (const item of items) {\n    const clean = item.name.trim();\n    if (clean.length > 0) {\n      total += clean.length;\n    }\n  }\n  return total;\n}\nfunction sumTitles(items: Entry[]): number {\n  let total = 0;\n  for (const item of items) {\n    const clean = item.title.trim();\n    if (clean.length > 0) {\n      total += clean.length;\n    }\n  }\n  return total;\n}\n",
        )],
    },
];
