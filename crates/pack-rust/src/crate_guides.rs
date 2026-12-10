//! Curated ecosystem guidance cards matched against direct dependencies in `Cargo.toml`.

use std::collections::BTreeMap;

/// Curated architectural guidance for a detected ecosystem crate family.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EcosystemGuide {
    /// Ecosystem family name (e.g. `tokio`, `bevy`, `rusqlite`).
    pub family: &'static str,
    /// Matching crates detected in dependencies.
    pub matched_crates: Vec<String>,
    /// Why this family needs special care in coding agents.
    pub rationale: &'static str,
    /// Concrete dos, don'ts, and framework exemptions.
    pub rules: Vec<&'static str>,
}

struct GuideSpec {
    family: &'static str,
    triggers: &'static [&'static str],
    rationale: &'static str,
    rules: &'static [&'static str],
}

const ECOSYSTEM_GUIDES: &[GuideSpec] = &[
    GuideSpec {
        family: "tokio",
        triggers: &["tokio", "tokio-util", "tokio-stream"],
        rationale: "Async executor deadlocks and memory blowups happen when sync primitives or unbounded queues sneak into tasks.",
        rules: &[
            "Never hold `std::sync::Mutex` / `RwLock` across `.await`; drop guards in a tight `{}` block or use `tokio::sync::Mutex`.",
            "Offload CPU work and blocking `std::fs` / `std::thread::sleep` calls with `tokio::task::spawn_blocking`.",
            "Use bounded `tokio::sync::mpsc::channel(cap)` instead of `unbounded_channel()` to enforce backpressure.",
            "In library crates, avoid `features = [\"full\"]`; request only the minimal features needed (e.g. `[\"sync\", \"time\"]`).",
        ],
    },
    GuideSpec {
        family: "bevy",
        triggers: &["bevy", "bevy_ecs", "bevy_app"],
        rationale: "Bevy builds system arguments via dependency injection, so generic Rust rules on imports and parameters misfire unless exempted, while ECS aliasing panics at runtime.",
        rules: &[
            "Exemptions: keep `use bevy::prelude::*;`, by-value `Res<T>` / `Query<...>` system params, and public fields on plain-data components.",
            "Soundness: never place two queries in the same system that can mutably access the same component without `Without<...>` or `ParamSet` (prevents B0001 first-frame panic).",
            "Do not call `.single().unwrap()` when entities can despawn; match `get_single()` cleanly.",
            "Remember `Commands` are deferred until the end of the schedule stage; order dependent systems explicitly.",
        ],
    },
    GuideSpec {
        family: "sqlite-sql",
        triggers: &["rusqlite", "sqlx", "libsql"],
        rationale: "SQLite WAL concurrency fails immediately with SQLITE_BUSY when DEFERRED read transactions attempt to upgrade to writes.",
        rules: &[
            "Start write transactions with `BEGIN IMMEDIATE` (`TransactionBehavior::Immediate`), never default `DEFERRED`.",
            "Configure `busy_timeout` and WAL mode once at connection initialization, and bind parameters rather than formatting SQL strings.",
        ],
    },
    GuideSpec {
        family: "serde-wire",
        triggers: &["serde", "serde_json", "toml", "rmp-serde"],
        rationale: "Partial schema deserialization and raw string-keyed JSON scraping allow producer/consumer contract drift.",
        rules: &[
            "Define wire DTO structs/enums once in a shared contract crate and destructure exhaustively without `..`.",
            "Prefer typed deserialization over repeated `.get(\"key\")` scraping; mark untrusted external payloads `#[serde(deny_unknown_fields)]` where appropriate.",
        ],
    },
    GuideSpec {
        family: "http-rpc",
        triggers: &["axum", "actix-web", "tonic", "hyper", "tower"],
        rationale: "Unbounded bodies, missing timeouts, and leaked internal error strings expose servers to DoS and data leaks.",
        rules: &[
            "Enforce explicit request body size limits, per-request timeouts, and concurrency caps.",
            "Return typed HTTP/RPC error responses; log detailed causes internally without leaking raw stack/SQL errors to clients.",
        ],
    },
    GuideSpec {
        family: "error-design",
        triggers: &["thiserror", "anyhow", "eyre"],
        rationale: "Library crates and binary entrypoints have different error contracts.",
        rules: &[
            "Library crates: expose concrete `thiserror` error enums implementing `Display` + `std::error::Error` — never leak `anyhow::Error` or `Box<dyn Error>` in public lib signatures.",
            "Application binaries: `anyhow::Result` is appropriate at top-level command boundaries; always attach `.context(...)` with file/input details.",
        ],
    },
    GuideSpec {
        family: "cli-clap",
        triggers: &["clap"],
        rationale: "Unclear CLI flags and raw booleans invite agent and operator misuse.",
        rules: &[
            "Prefer `ValueEnum` over raw `bool` mode flags and provide actionable `--help` examples and exit-code docs.",
        ],
    },
    GuideSpec {
        family: "http-client",
        triggers: &["reqwest", "ureq"],
        rationale: "Default HTTP clients without timeouts hang forever, and native OpenSSL complicates cross-compilation.",
        rules: &[
            "Always set explicit connect and total request timeouts, and reuse a single client instance across requests.",
            "Prefer `rustls` TLS backends over `native-tls` / `openssl-sys` for portable builds across macOS, Linux, and Windows.",
        ],
    },
    GuideSpec {
        family: "rayon",
        triggers: &["rayon"],
        rationale: "CPU-bound work-stealing pools must stay isolated from async reactor threads.",
        rules: &[
            "When combining `rayon` with async (`tokio`), dispatch parallel work via `spawn_blocking` or a oneshot channel instead of calling `.par_iter()` directly inside an async task.",
        ],
    },
    GuideSpec {
        family: "ffi-bridge",
        triggers: &["pyo3", "napi", "napi-derive", "wasm-bindgen"],
        rationale: "Cross-language FFI boundaries must preserve source behavior, panic safety, and memory invariants.",
        rules: &[
            "Confine `unsafe` to minimal audited FFI shims with concrete `// SAFETY:` invariants and never unwind Rust panics across FFI boundaries.",
            "Validate behavioral parity with recorded differential inputs and error-type checks (`PORTING.md`).",
        ],
    },
];

pub(crate) fn match_ecosystem_guides(
    direct_deps: &BTreeMap<String, Option<String>>,
) -> Vec<EcosystemGuide> {
    let mut guides = Vec::new();
    for spec in ECOSYSTEM_GUIDES {
        let matched: Vec<String> = spec
            .triggers
            .iter()
            .filter(|t| direct_deps.contains_key(**t))
            .map(|t| (*t).to_string())
            .collect();
        if !matched.is_empty() {
            guides.push(EcosystemGuide {
                family: spec.family,
                matched_crates: matched,
                rationale: spec.rationale,
                rules: spec.rules.to_vec(),
            });
        }
    }
    guides
}
