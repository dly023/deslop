//! Single-source planted broken/clean probes driving both `able_to_fail` and `deslop selftest`.

use core_contract::types::RuleProbe;

/// Able-to-fail probes covering all 36 Rust D0 rules.
pub const RUST_PROBES: &[RuleProbe] = &[
    RuleProbe {
        rule_id: "RUST_PROD_UNWRAP",
        bad_files: &[("src/main.rs", "fn f(x: Option<i32>) -> i32 { x.unwrap() }")],
        good_files: &[(
            "src/main.rs",
            "fn f(x: Option<i32>) -> i32 { x.unwrap_or(0) }",
        )],
    },
    RuleProbe {
        rule_id: "RUST_PROD_PANIC",
        bad_files: &[("src/main.rs", "fn f() { panic!(\"boom\"); }")],
        good_files: &[(
            "src/main.rs",
            "fn f() -> Result<(), &'static str> { Err(\"bad state\") }",
        )],
    },
    RuleProbe {
        rule_id: "RUST_DROP_PANIC",
        bad_files: &[(
            "src/main.rs",
            "struct G; impl Drop for G { fn drop(&mut self) { Some(1).unwrap(); } }",
        )],
        good_files: &[(
            "src/main.rs",
            "struct G; impl Drop for G { fn drop(&mut self) { let _x = 1; } }",
        )],
    },
    RuleProbe {
        rule_id: "RUST_DBG_OR_TODO",
        bad_files: &[("src/main.rs", "fn f(x: i32) -> i32 { dbg!(x) }")],
        good_files: &[("src/main.rs", "fn f(x: i32) -> i32 { x + 1 }")],
    },
    RuleProbe {
        rule_id: "RUST_UNDOCUMENTED_UNSAFE",
        bad_files: &[("src/main.rs", "fn f() { unsafe { } }")],
        good_files: &[(
            "src/main.rs",
            "fn f() {\n    // SAFETY: No pointer dereference or aliasing violation exists.\n    unsafe { }\n}",
        )],
    },
    RuleProbe {
        rule_id: "RUST_WEAK_SAFETY_COMMENT",
        bad_files: &[(
            "src/main.rs",
            "fn f() {\n    // SAFETY: ok\n    unsafe { }\n}",
        )],
        good_files: &[(
            "src/main.rs",
            "fn f() {\n    // SAFETY: Slice index is bounds-checked immediately above this call.\n    unsafe { }\n}",
        )],
    },
    RuleProbe {
        rule_id: "RUST_ALLOW_WITHOUT_REASON",
        bad_files: &[("src/main.rs", "#[allow(clippy::too_many_lines)]\nfn f() {}")],
        good_files: &[(
            "src/main.rs",
            "#[expect(clippy::too_many_lines, reason = \"State machine transition table stays readable together\")]\nfn f() {}",
        )],
    },
    RuleProbe {
        rule_id: "RUST_BROAD_ALLOW",
        bad_files: &[("src/main.rs", "#[allow(warnings)]\nfn f() {}")],
        good_files: &[(
            "src/main.rs",
            "#[expect(dead_code, reason = \"Retained for Unix platform configuration parity\")]\nfn f() {}",
        )],
    },
    RuleProbe {
        rule_id: "RUST_TRIVIAL_LINT_REASON",
        bad_files: &[(
            "src/main.rs",
            "#[expect(dead_code, reason = \"fix\")]\nfn f() {}",
        )],
        good_files: &[(
            "src/main.rs",
            "#[expect(dead_code, reason = \"Used by Windows backend only under conditional cfg\")]\nfn f() {}",
        )],
    },
    RuleProbe {
        rule_id: "RUST_PRINTLN_IN_LIB",
        bad_files: &[
            ("src/helpers.rs", "pub fn f() { println!(\"hello\"); }"),
            ("src/lib.rs", "pub mod helpers;"),
            ("Cargo.toml", "[package]\nname = \"mylib\"\n"),
        ],
        good_files: &[
            ("src/helpers.rs", "pub fn f() -> &'static str { \"hello\" }"),
            ("src/lib.rs", "pub mod helpers;"),
            ("Cargo.toml", "[package]\nname = \"mylib\"\n"),
        ],
    },
    RuleProbe {
        rule_id: "RUST_RAW_BOOL_PARAM",
        bad_files: &[("src/main.rs", "fn save(force: bool) { let _ = force; }")],
        good_files: &[(
            "src/main.rs",
            "enum Mode { Keep, Force } fn save(mode: Mode) { let _ = mode; }",
        )],
    },
    RuleProbe {
        rule_id: "RUST_BOX_DYN_ERROR_API",
        bad_files: &[(
            "src/main.rs",
            "pub fn run() -> Result<(), Box<dyn std::error::Error>> { Ok(()) }",
        )],
        good_files: &[(
            "src/main.rs",
            "pub fn run() -> Result<(), String> { Ok(()) }",
        )],
    },
    RuleProbe {
        rule_id: "RUST_MUTEX_ACROSS_AWAIT",
        bad_files: &[(
            "src/main.rs",
            "async fn work(m: &std::sync::Mutex<i32>) { let _g = m.lock(); fetch().await; }",
        )],
        good_files: &[(
            "src/main.rs",
            "async fn work(m: &std::sync::Mutex<i32>) { { let _g = m.lock(); } let _m = std::sync::Mutex::new(1); fetch().await; }",
        )],
    },
    RuleProbe {
        rule_id: "RUST_BLOCKING_IN_ASYNC",
        bad_files: &[(
            "src/main.rs",
            "async fn work() { let _ = std::fs::read_to_string(\"a\"); }",
        )],
        good_files: &[(
            "src/main.rs",
            "async fn work() { let _v = 42; }\nfn load_sync() { let _ = std::fs::read_to_string(\"a\"); }",
        )],
    },
    RuleProbe {
        rule_id: "RUST_SILENT_ERROR_DROP",
        bad_files: &[("src/main.rs", "fn f() { let _ = tx.send(1); }")],
        good_files: &[(
            "src/main.rs",
            "fn f() -> Result<(), String> { tx.send(1).map_err(|e| e.to_string()) }",
        )],
    },
    RuleProbe {
        rule_id: "RUST_TRANSMUTE",
        bad_files: &[(
            "src/main.rs",
            "fn f(x: u32) -> i32 { std::mem::transmute(x) }",
        )],
        good_files: &[(
            "src/main.rs",
            "fn f(x: u32) -> i32 { i32::from_ne_bytes(x.to_ne_bytes()) }",
        )],
    },
    RuleProbe {
        rule_id: "RUST_UNBOUNDED_CHANNEL",
        bad_files: &[(
            "src/main.rs",
            "fn f() { let (_tx, _rx) = tokio::sync::mpsc::unbounded_channel::<i32>(); }",
        )],
        good_files: &[(
            "src/main.rs",
            "fn f() { let (_tx, _rx) = tokio::sync::mpsc::channel::<i32>(64); }",
        )],
    },
    RuleProbe {
        rule_id: "RUST_UNREAD_PIPED_STDIO",
        bad_files: &[(
            "src/main.rs",
            "fn f() { let _c = std::process::Command::new(\"ls\").stdout(std::process::Stdio::piped()).spawn(); }",
        )],
        good_files: &[(
            "src/main.rs",
            "fn f() { let _c = std::process::Command::new(\"ls\").stdin(std::process::Stdio::piped()).spawn(); let _o = std::process::Command::new(\"ls\").stdout(std::process::Stdio::piped()).spawn().map(|mut c| { let _ = c.stdout.take(); }); }",
        )],
    },
    RuleProbe {
        rule_id: "RUST_UNBOUNDED_DEFLATE",
        bad_files: &[(
            "src/main.rs",
            "fn f(b: &[u8]) { let mut d = DeflateDecoder::new(b); let mut o = vec![]; d.read_to_end(&mut o); }",
        )],
        good_files: &[(
            "src/main.rs",
            "fn f(b: &[u8]) { let d = DeflateDecoder::new(b).take(1024); let mut o = vec![]; d.read_to_end(&mut o); }",
        )],
    },
    RuleProbe {
        rule_id: "RUST_SQLITE_DEFERRED_TX",
        bad_files: &[(
            "src/main.rs",
            concat!(
                "fn f(conn: &Conn) { let _tx = conn.transaction(); let _s = \"BEGIN ",
                "DEFERRED\"; }"
            ),
        )],
        good_files: &[(
            "src/main.rs",
            "fn has_sql_begin_deferred(conn: &Conn) { let _tx = conn.transaction_with_behavior(Immediate); }",
        )],
    },
    RuleProbe {
        rule_id: "RUST_UNCACHED_REGEX",
        bad_files: &[(
            "src/main.rs",
            "fn compile_bad(pat: &str) -> bool { Regex::new(pat).is_ok() }\nfn run(s: &str) -> bool { compile_bad(s) }\n",
        )],
        good_files: &[(
            "src/main.rs",
            "static RE: LazyLock<Vec<Regex>> = LazyLock::new(|| vec![compile_ok(\"abc\")]);\nfn compile_ok(p: &str) -> Regex { Regex::new(p).expect(\"const regex\") }\nfn cached(k: &str) -> Option<Regex> {\n    static CACHE: LazyLock<std::sync::Mutex<Vec<Regex>>> = LazyLock::new(|| std::sync::Mutex::new(Vec::new()));\n    let _g = CACHE.lock();\n    Regex::new(k).ok()\n}\n",
        )],
    },
    RuleProbe {
        rule_id: "RUST_WILDCARD_REEXPORT",
        bad_files: &[("src/main.rs", "pub use inner::*;")],
        good_files: &[("src/main.rs", "pub use inner::Widget;")],
    },
    RuleProbe {
        rule_id: "RUST_MISSING_MOD_FILE",
        bad_files: &[("src/main.rs", "mod phantom_module;")],
        good_files: &[("src/main.rs", "mod phantom_module {}")],
    },
    RuleProbe {
        rule_id: "RUST_CLONE_DENSITY",
        bad_files: &[(
            "src/main.rs",
            "fn f(s: String) {\nlet _ = (s.clone(), s.clone(), s.clone(), s.clone(), s.clone(), s.clone(), s.clone(), s.clone());\n}",
        )],
        good_files: &[("src/main.rs", "fn f(s: &str) { let _ = (s, s); }")],
    },
    RuleProbe {
        rule_id: "RUST_UNPINNED_GIT_DEP",
        bad_files: &[(
            "Cargo.toml",
            "[package]\nname = \"demo\"\n[dependencies]\nfoo = { git = \"https://example.com/foo.git\" }",
        )],
        good_files: &[(
            "Cargo.toml",
            "[package]\nname = \"demo\"\n[dependencies]\nfoo = { git = \"https://example.com/foo.git\", rev = \"abc1234\" }",
        )],
    },
    RuleProbe {
        rule_id: "RUST_WILDCARD_DEP_VERSION",
        bad_files: &[(
            "Cargo.toml",
            "[package]\nname = \"demo\"\n[dependencies]\nfoo = \"*\"",
        )],
        good_files: &[(
            "Cargo.toml",
            "[package]\nname = \"demo\"\n[dependencies]\nfoo = \"1.0\"",
        )],
    },
    RuleProbe {
        rule_id: "RUST_TOKIO_FULL_IN_LIB",
        bad_files: &[
            (
                "Cargo.toml",
                "[package]\nname = \"demo\"\n[dependencies]\ntokio = { version = \"1\", features = [\"full\"] }",
            ),
            ("src/lib.rs", "pub fn ok() {}"),
        ],
        good_files: &[
            (
                "Cargo.toml",
                "[package]\nname = \"demo\"\n[dependencies]\ntokio = { version = \"1\", features = [\"sync\"] }",
            ),
            ("src/lib.rs", "pub fn ok() {}"),
        ],
    },
    RuleProbe {
        rule_id: "RUST_OPENSSL_SYS_DEP",
        bad_files: &[(
            "Cargo.toml",
            "[package]\nname = \"demo\"\n[dependencies]\nopenssl = \"0.10\"",
        )],
        good_files: &[(
            "Cargo.toml",
            "[package]\nname = \"demo\"\n[dependencies]\nrustls = \"0.23\"",
        )],
    },
    RuleProbe {
        rule_id: "RUST_OVERFLOW_CHECKS_DISABLED",
        bad_files: &[(
            "Cargo.toml",
            "[package]\nname = \"demo\"\n[profile.release]\noverflow-checks = false",
        )],
        good_files: &[(
            "Cargo.toml",
            "[package]\nname = \"demo\"\n[profile.release]\noverflow-checks = true",
        )],
    },
    RuleProbe {
        rule_id: "RUST_DENY_WARNINGS_IN_SRC",
        bad_files: &[("src/main.rs", "#![deny(warnings)]\nfn main() {}")],
        good_files: &[("src/main.rs", "#![forbid(unsafe_code)]\nfn main() {}")],
    },
    RuleProbe {
        rule_id: "RUST_ALLOW_OVER_EXPECT",
        bad_files: &[(
            "src/main.rs",
            "#[allow(dead_code, reason = \"Retained for Unix backend configuration parity\")]\nfn helper() {}",
        )],
        good_files: &[(
            "src/main.rs",
            "#[expect(dead_code, reason = \"Retained for Unix backend configuration parity\")]\nfn helper() {}",
        )],
    },
    RuleProbe {
        rule_id: "RUST_BORROWED_OWNED_PARAM",
        bad_files: &[(
            "src/main.rs",
            "fn greet(name: &String) -> usize { name.len() }",
        )],
        good_files: &[(
            "src/main.rs",
            "fn greet(name: &str) -> usize { name.len() }",
        )],
    },
    RuleProbe {
        rule_id: "RUST_GLOB_IMPORT",
        bad_files: &[("src/main.rs", "use std::collections::*;\nfn main() {}")],
        good_files: &[(
            "src/main.rs",
            "use std::collections::BTreeMap;\nfn main() { let _m: BTreeMap<u8, u8> = BTreeMap::new(); }",
        )],
    },
    RuleProbe {
        rule_id: "RUST_POISON_INTO_INNER",
        bad_files: &[(
            "src/main.rs",
            "use std::sync::Mutex;\nfn read(m: &Mutex<i32>) -> i32 { *m.lock().unwrap_or_else(|e| e.into_inner()) }",
        )],
        good_files: &[(
            "src/main.rs",
            "use std::sync::Mutex;\nfn read(m: &Mutex<i32>) -> Result<i32, &'static str> { m.lock().map(|g| *g).map_err(|_| \"mutex poisoned\") }",
        )],
    },
    RuleProbe {
        rule_id: "RUST_MEM_FORGET",
        bad_files: &[("src/main.rs", "fn leak(s: String) { std::mem::forget(s); }")],
        good_files: &[(
            "src/main.rs",
            "fn keep(s: String) -> std::mem::ManuallyDrop<String> { std::mem::ManuallyDrop::new(s) }",
        )],
    },
    RuleProbe {
        rule_id: "RUST_UNJUSTIFIED_IGNORE_TEST",
        bad_files: &[(
            "tests/integration.rs",
            "#[test]\n#[ignore]\nfn live_db() {}",
        )],
        good_files: &[(
            "tests/integration.rs",
            "#[test]\n#[ignore = \"Requires live Postgres socket running on localhost:5432\"]\nfn live_db() {}",
        )],
    },
    RuleProbe {
        rule_id: "RUST_UTF8_BYTE_SLICE",
        bad_files: &[(
            "src/main.rs",
            "pub fn preview(s: &str) -> &str { &s[..8] }\n",
        )],
        good_files: &[(
            "src/main.rs",
            "pub fn preview(s: &str) -> String { s.chars().take(8).collect() }\n",
        )],
    },
    RuleProbe {
        rule_id: "RUST_HTTP_CLIENT_NO_TIMEOUT",
        bad_files: &[(
            "src/main.rs",
            "pub fn client() -> reqwest::Client { reqwest::Client::new() }\n",
        )],
        good_files: &[(
            "src/main.rs",
            "pub fn client() -> reqwest::Client { reqwest::Client::builder().timeout(std::time::Duration::from_secs(30)).build().unwrap_or_default() }\n",
        )],
    },
    RuleProbe {
        rule_id: "RUST_UNBOUNDED_BODY_TO_BYTES",
        bad_files: &[(
            "src/main.rs",
            "async fn read(body: Body) { let _ = axum::body::to_bytes(body, usize::MAX).await; }\n",
        )],
        good_files: &[(
            "src/main.rs",
            "const MAX_BODY: usize = 4 * 1024 * 1024;\nasync fn read(body: Body) -> usize { axum::body::to_bytes(body, MAX_BODY).await.map(|b| b.len()).unwrap_or(0) }\n",
        )],
    },
    RuleProbe {
        rule_id: "RUST_DUPLICATE_HELPER",
        bad_files: &[
            (
                "Cargo.toml",
                "[package]\nname = \"dup_demo\"\nversion = \"0.1.0\"\n",
            ),
            (
                "src/a.rs",
                "fn alpha(items: &[String]) -> usize {\n    let mut total = 0usize;\n    for item in items {\n        let trimmed = item.trim();\n        if !trimmed.is_empty() {\n            total += trimmed.len();\n        }\n    }\n    total\n}\n",
            ),
            (
                "src/b.rs",
                "fn beta(entries: &[String]) -> usize {\n    let mut acc = 0usize;\n    for entry in entries {\n        let clean = entry.trim();\n        if !clean.is_empty() {\n            acc += clean.len();\n        }\n    }\n    acc\n}\n",
            ),
        ],
        good_files: &[
            (
                "Cargo.toml",
                "[package]\nname = \"dup_demo\"\nversion = \"0.1.0\"\n",
            ),
            (
                "src/a.rs",
                "fn alpha(items: &[Item]) -> usize {\n    let mut total = 0usize;\n    for item in items {\n        let trimmed = item.name.trim();\n        if !trimmed.is_empty() {\n            total += trimmed.len();\n        }\n    }\n    total\n}\n",
            ),
            (
                "src/b.rs",
                "fn beta(items: &[Item]) -> usize {\n    let mut total = 0usize;\n    for item in items {\n        let trimmed = item.title.trim();\n        if !trimmed.is_empty() {\n            total += trimmed.len();\n        }\n    }\n    total\n}\n",
            ),
        ],
    },
    RuleProbe {
        rule_id: "RUST_POLLING_SLEEP_LOOP",
        bad_files: &[(
            "src/lib.rs",
            "use std::time::Duration;\nasync fn wait_ready(flag: &std::sync::atomic::AtomicBool) {\n    loop {\n        if flag.load(std::sync::atomic::Ordering::Acquire) { break; }\n        tokio::time::sleep(Duration::from_millis(25)).await;\n    }\n}\n",
        )],
        good_files: &[(
            "src/lib.rs",
            "use std::time::Duration;\nasync fn wait_ready(notify: &tokio::sync::Notify) {\n    notify.notified().await;\n}\nasync fn retry_with_backoff() {\n    let mut delay = 20u64;\n    loop {\n        tokio::time::sleep(Duration::from_millis(delay)).await;\n        delay = delay.saturating_mul(2);\n    }\n}\n",
        )],
    },
    RuleProbe {
        rule_id: "RUST_SERDE_VALUE_ROUNDTRIP",
        bad_files: &[(
            "src/lib.rs",
            "fn convert(src: &Src) -> Result<Dst, serde_json::Error> {\n    serde_json::from_value(serde_json::to_value(src)?)\n}\n",
        )],
        good_files: &[(
            "src/lib.rs",
            "fn convert(raw: &str) -> Result<Dst, serde_json::Error> {\n    serde_json::from_str(raw)\n}\n",
        )],
    },
    RuleProbe {
        rule_id: "RUST_NESTED_LOCK_MAP",
        bad_files: &[(
            "src/lib.rs",
            "use std::collections::HashMap;\nuse std::sync::Arc;\nuse tokio::sync::Mutex;\npub struct Registry {\n    items: Mutex<HashMap<String, Arc<Mutex<usize>>>>,\n}\n",
        )],
        good_files: &[(
            "src/lib.rs",
            "use std::collections::HashMap;\nuse std::sync::{Arc, Mutex, RwLock};\npub struct Registry {\n    items: RwLock<HashMap<String, usize>>,\n    locks: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,\n}\n",
        )],
    },
];
