#![cfg(test)]

use super::*;
use core_contract::types::{FileScope, Lang};
use core_scanner::walker::new_scanned_file;

fn scan_ts_src(path: &str, src: &str) -> Vec<Finding> {
    let file = new_scanned_file(
        path.to_string(),
        path.into(),
        Lang::TypeScript,
        FileScope::Production,
    );
    let raw_lines: Vec<&str> = src.lines().collect();
    scan_ts_ast(&file, src, &raw_lines).unwrap()
}

#[test]
fn ast_async_no_await_respects_nested_arrow_boundaries() {
    let src = "\
export async function outer() {
  const inner = async () => await fetch('/api');
  return inner();
}
export async function cleanForAwait(stream: AsyncIterable<string>) {
  for await (const chunk of stream) {
    processItem(chunk);
  }
}
";
    let hits = scan_ts_src("src/a.ts", src);
    let summary: Vec<(&str, usize)> = hits.iter().map(|f| (f.rule_id.as_str(), f.line)).collect();
    assert_eq!(summary, vec![("TS_ASYNC_NO_AWAIT", 1)]);
}

#[test]
fn ast_catches_multiline_comment_empty_catch_and_skips_non_type_any() {
    let src = "\
const s = \"foo: any\";
const obj = { any: 1 };
type Bad = Record<string, any>;
try {
  work();
} catch (err) {
  /* ignored intentionally */
}
";
    let hits = scan_ts_src("src/b.tsx", src);
    let summary: Vec<(&str, usize)> = hits.iter().map(|f| (f.rule_id.as_str(), f.line)).collect();
    assert_eq!(summary, vec![("TS_EXPLICIT_ANY", 3), ("TS_EMPTY_CATCH", 6)]);
}

#[test]
fn ast_detects_voided_promises_fallback_secrets_and_falls_back_on_broken_syntax() {
    let clean_and_voided = "\
export function f() {
  void 0;
  void sync().then(ok);
  void sync().then(ok).catch(err);
}
export const PW_OK = import.meta.env.API_SECRET ?? \"\";
export const PW_BAD = import.meta.env.API_SECRET ?? `fallback-key`;
";
    let hits = scan_ts_src("src/c.ts", clean_and_voided);
    let summary: Vec<(&str, usize)> = hits.iter().map(|f| (f.rule_id.as_str(), f.line)).collect();
    assert_eq!(
        summary,
        vec![
            ("TS_VOIDED_PROMISE", 3),
            ("TS_HARDCODED_FALLBACK_SECRET", 7),
        ]
    );

    let broken = "export async function broken( {\n  try { a(); } catch (e) {}\n";
    let file = new_scanned_file(
        "src/broken.ts".to_string(),
        "src/broken.ts".into(),
        Lang::TypeScript,
        FileScope::Production,
    );
    let raw_lines: Vec<&str> = broken.lines().collect();
    assert!(scan_ts_ast(&file, broken, &raw_lines).is_none());
}
