#![cfg(test)]

use super::*;
use crate::ast::regions::strip_rust_with_parsed_ast;
use core_contract::types::{FileScope, Lang};
use core_scanner::walker::new_scanned_file;

fn scan_async_src(src: &str) -> Vec<Finding> {
    let file = new_scanned_file(
        "src/lib.rs".to_string(),
        "src/lib.rs".into(),
        Lang::Rust,
        FileScope::Production,
    );
    let raw_lines: Vec<&str> = src.lines().collect();
    let parsed = syn::parse_file(src).unwrap();
    let stripped = strip_rust_with_parsed_ast(src, Some(&parsed));
    let full_code: String = stripped
        .iter()
        .filter(|l| !l.in_test)
        .map(|l| l.code.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    let mut findings = Vec::new();
    collect_async_findings(
        &file,
        &raw_lines,
        &stripped,
        &parsed,
        &full_code,
        &mut findings,
    );
    findings
}

#[test]
fn flags_mutex_across_await_basic_multiline_and_nested_if() {
    let basic =
        "async fn f(m: &std::sync::Mutex<i32>) {\n    let _g = m.lock();\n    fetch().await;\n}\n";
    let hits = scan_async_src(basic);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].rule_id, "RUST_MUTEX_ACROSS_AWAIT");
    assert_eq!(hits[0].line, 2);

    let multiline = "async fn f(m: &std::sync::Mutex<i32>) {\n    let g = m\n        .lock()\n        .unwrap();\n    fetch().await;\n}\n";
    let multi_hits = scan_async_src(multiline);
    assert_eq!(multi_hits.len(), 1);
    assert_eq!(multi_hits[0].rule_id, "RUST_MUTEX_ACROSS_AWAIT");
    assert_eq!(multi_hits[0].line, 2);

    let nested_if = "async fn f(m: &std::sync::Mutex<i32>, ok: bool) {\n    let g = m.lock();\n    if ok {\n        fetch().await;\n    }\n    let _ = g;\n}\n";
    let nested_hits = scan_async_src(nested_if);
    assert_eq!(nested_hits.len(), 1);
    assert_eq!(nested_hits[0].rule_id, "RUST_MUTEX_ACROSS_AWAIT");
    assert_eq!(nested_hits[0].line, 2);
}

#[test]
fn ignores_safe_mutex_patterns() {
    let chained = "async fn f(m: &std::sync::Mutex<Vec<u8>>) {\n    let n = m.lock().unwrap().len();\n    fetch(n).await;\n}\n";
    assert!(scan_async_src(chained).is_empty());

    let dropped = "async fn f(m: &std::sync::Mutex<i32>) {\n    let g = m.lock().unwrap();\n    let _v = *g;\n    drop(g);\n    fetch().await;\n}\n";
    assert!(scan_async_src(dropped).is_empty());

    let tokio_lock = "async fn f(m: &tokio::sync::Mutex<i32>) {\n    let _g = m.lock().await;\n    fetch().await;\n}\n";
    assert!(scan_async_src(tokio_lock).is_empty());

    let sync_fn = "fn f(m: &std::sync::Mutex<i32>) {\n    let _g = m.lock();\n}\n";
    assert!(scan_async_src(sync_fn).is_empty());

    let inner_scope = "async fn f(m: &std::sync::Mutex<i32>) {\n    {\n        let _g = m.lock();\n    }\n    fetch().await;\n}\n";
    assert!(scan_async_src(inner_scope).is_empty());
}

#[test]
fn flags_blocking_in_async_and_allows_spawn_blocking_closure() {
    let std_fs = "async fn f() {\n    let _ = std::fs::read(\"a\");\n}\n";
    let h1 = scan_async_src(std_fs);
    assert_eq!(h1.len(), 1);
    assert_eq!(h1[0].rule_id, "RUST_BLOCKING_IN_ASYNC");

    let imported_fs = "use std::fs;\nasync fn f() {\n    let _ = fs::read(\"a\");\n}\n";
    let h2 = scan_async_src(imported_fs);
    assert_eq!(h2.len(), 1);
    assert_eq!(h2[0].rule_id, "RUST_BLOCKING_IN_ASYNC");

    let spawn_blocking =
        "async fn f() {\n    let _ = tokio::task::spawn_blocking(|| std::fs::read(\"a\"));\n}\n";
    assert!(scan_async_src(spawn_blocking).is_empty());

    let sync_only = "fn f() {\n    let _ = std::fs::read(\"a\");\n}\n";
    assert!(scan_async_src(sync_only).is_empty());

    let tokio_fs = "async fn f() {\n    let _ = tokio::fs::read(\"a\").await;\n}\n";
    assert!(scan_async_src(tokio_fs).is_empty());
}

#[test]
fn covers_rwlock_variants_async_scopes_blocking_sleep_and_awaits_inside_closures() {
    let rw_and_wrappers = "\
use std::sync::{Mutex, RwLock};
async fn f(rw: &RwLock<i32>) -> Result<(), ()> {
    let _r: _ = rw.read().map_err(|_| ())?;
    let _w = (rw.write()).expect(\"ok\");
    let _g = async_get().await.lock().unwrap();
    fetch().await;
    Ok(())
}
";
    let rw_hits = scan_async_src(rw_and_wrappers);
    assert_eq!(
        rw_hits.len(),
        2,
        "expected _w and _g across await: {rw_hits:?}"
    );

    let rw_read_direct = "\
use std::sync::{Mutex, RwLock};
async fn f(rw: &RwLock<i32>, m: &Mutex<i32>) -> Result<(), ()> {
    let r = rw.read()?;
    let g = (m.lock()).expect(\"locked\");
    drop((g));
    fetch().await;
    let _ = r;
    Ok(())
}
";
    let r_hits = scan_async_src(rw_read_direct);
    assert_eq!(r_hits.len(), 1);
    assert_eq!(r_hits[0].line, 3);

    let scopes_and_sleep = "\
struct S;
impl S { async fn m() { std::thread::sleep(std::time::Duration::from_millis(1)); } }
trait T { async fn t() { std::fs::read(\"a\"); } }
fn sync_outer() {
    let _b = async { std::fs::read(\"a\"); std::fs::write(\"b\", \"\"); };
    let _c = async || {
        use std::thread;
        thread::sleep(std::time::Duration::from_millis(1));
    };
}
#[tokio::test]
async fn in_test_ignored() { std::fs::read(\"a\"); }
";
    let scope_hits = scan_async_src(scopes_and_sleep);
    assert_eq!(
        scope_hits.len(),
        4,
        "impl, trait, async-block(deduped), and async-closure: {scope_hits:?}"
    );

    let nested_non_executing = "\
async fn f(m: &std::sync::Mutex<i32>) {
    let _g = m.lock();
    let _lazy = async { fetch().await };
    let _cb = || async { fetch().await };
    async fn inner() { fetch().await }
}
";
    assert!(scan_async_src(nested_non_executing).is_empty());

    let file = new_scanned_file(
        "tests/t.rs".to_string(),
        "tests/t.rs".into(),
        Lang::Rust,
        FileScope::Test,
    );
    let parsed = syn::parse_file("async fn f() { std::fs::read(\"a\"); }").unwrap();
    let stripped = crate::strip::strip_rust_file("async fn f() { std::fs::read(\"a\"); }");
    let mut out = Vec::new();
    collect_async_findings(&file, &[], &stripped, &parsed, "std::fs", &mut out);
    assert!(out.is_empty());
}

#[test]
fn covers_block_guards_non_blocking_paths_and_typed_mutex_binding() {
    let sync_with_await =
        "fn f(m: &std::sync::Mutex<i32>) {\n    let _g = m.lock();\n    fetch().await;\n}\n";
    assert!(scan_async_src(sync_with_await).is_empty());

    let parking_lot = "async fn f(m: &parking_lot::Mutex<i32>) {\n    let _g = m.lock();\n    fetch().await;\n}\n";
    assert!(scan_async_src(parking_lot).is_empty());

    let non_blocking_body = "async fn f() {\n    std::env::var(\"X\");\n    std::thread::spawn(|| {});\n    String::new();\n    other::sleep(1);\n    env::var(\"Y\");\n    thread::spawn(|| {});\n}\n";
    assert!(scan_async_src(non_blocking_body).is_empty());
    let prefixed_non_blocking = format!("use std::fs;\nuse std::thread;\n{non_blocking_body}");
    assert!(scan_async_src(&prefixed_non_blocking).is_empty());

    let typed_binding = "async fn f(m: &std::sync::Mutex<i32>) {\n    let g: std::sync::MutexGuard<'_, i32> = m.lock().unwrap();\n    fetch().await;\n    let _ = g;\n}\n";
    let typed_hits = scan_async_src(typed_binding);
    assert_eq!(typed_hits.len(), 1);
    assert_eq!(typed_hits[0].rule_id, "RUST_MUTEX_ACROSS_AWAIT");
    assert_eq!(typed_hits[0].line, 2);
}

#[test]
fn descends_into_select_join_and_skips_macro_rules_definitions() {
    let src = "\
async fn run() {
    tokio::select! {
        biased;
        _ = wait_a() => {
            let _ = std::fs::read(\"a\");
        }
        _ = wait_b() => {}
    }
    let _ = tokio::join!(ready(), std::fs::read(\"b\"));
}
macro_rules! def_only {
    () => {
        async fn inside_macro() { let _ = std::fs::read(\"c\"); }
    };
}
";
    let hits = scan_async_src(src);
    let summary: Vec<(&str, usize)> = hits.iter().map(|f| (f.rule_id.as_str(), f.line)).collect();
    assert_eq!(
        summary,
        vec![("RUST_BLOCKING_IN_ASYNC", 5), ("RUST_BLOCKING_IN_ASYNC", 9),]
    );

    let item_and_siblings = "\
wrap_item! {
    async fn top_wrapped() { let _ = std::fs::read(\"item\"); }
}
async fn seq_and_stmt_macros(m: &std::sync::Mutex<i32>) {
    m1!(1);
    m2!(2);
    m3!(3);
    m4!(4);
    stmt_wrap! {
        let _g = m.lock();
        fetch().await;
    }
}
fn sync_stmt_macro(m: &std::sync::Mutex<i32>) {
    stmt_wrap! { let _g = m.lock(); fetch().await; }
}
";
    let item_hits = scan_async_src(item_and_siblings);
    let item_summary: Vec<(&str, usize)> = item_hits
        .iter()
        .map(|f| (f.rule_id.as_str(), f.line))
        .collect();
    assert_eq!(
        item_summary,
        vec![
            ("RUST_BLOCKING_IN_ASYNC", 2),
            ("RUST_MUTEX_ACROSS_AWAIT", 10),
        ]
    );

    let parking_only = "\
async fn parking_stmt_macro(m: &parking_lot::Mutex<i32>) {
    stmt_wrap! { let _g = m.lock(); fetch().await; }
}
";
    assert!(scan_async_src(parking_only).is_empty());
}
